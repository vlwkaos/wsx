// Boot-without-login probe: what a process in this launchd context can reach.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <Security/Security.h>
#include <bsm/audit.h>
#include <bsm/audit_session.h>
#include <servers/bootstrap.h>
#include <pwd.h>
#include <util.h>
int main(int argc, char **argv) {
  @autoreleasepool {
    auditinfo_addr_t ai; if (getaudit_addr(&ai, sizeof ai) == 0)
      printf("audit_session asid=%d flags=0x%llx graphic=%d console=%d\n", ai.ai_asid, (unsigned long long)ai.ai_flags,
        !!(ai.ai_flags & AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS), !!(ai.ai_flags & AU_SESSION_FLAG_HAS_CONSOLE_ACCESS));
    const char *svc[] = {"com.apple.system.opendirectoryd.libinfo","com.apple.logd","com.apple.sysmond",
      "com.apple.system.notification_center","com.apple.SecurityServer","com.apple.windowserver.active",
      "com.apple.pasteboard.1","com.apple.coreservices.launchservicesd","com.apple.tccd","com.apple.tccd.system", 0};
    for (int i = 0; svc[i]; i++) { mach_port_t p = MACH_PORT_NULL;
      kern_return_t kr = bootstrap_look_up(bootstrap_port, svc[i], &p);
      printf("mach %s %s\n", svc[i], kr == KERN_SUCCESS ? "ok" : bootstrap_strerror(kr)); }
    struct passwd *pw = getpwuid(getuid()); printf("getpwuid %s\n", pw ? pw->pw_name : "FAILED");
    int m, s; printf("openpty %s\n", openpty(&m, &s, NULL, NULL, NULL) == 0 ? "ok" : "FAILED");
    id<MTLDevice> dev = MTLCreateSystemDefaultDevice(); printf("metal_device %s\n", dev ? dev.name.UTF8String : "NONE");
    if (dev) { NSError *e = nil;
      id<MTLLibrary> lib = [dev newLibraryWithSource:@"kernel void k(device float *a [[buffer(0)]], uint i [[thread_position_in_grid]]) { a[i] = a[i] * 2.0; }" options:nil error:&e];
      id<MTLFunction> f = [lib newFunctionWithName:@"k"];
      id<MTLComputePipelineState> ps = f ? [dev newComputePipelineStateWithFunction:f error:&e] : nil;
      float v = 21; id<MTLBuffer> b = [dev newBufferWithBytes:&v length:4 options:MTLResourceStorageModeShared];
      id<MTLCommandQueue> q = [dev newCommandQueue]; id<MTLCommandBuffer> cb = [q commandBuffer];
      id<MTLComputeCommandEncoder> enc = [cb computeCommandEncoder];
      if (ps) { [enc setComputePipelineState:ps]; [enc setBuffer:b offset:0 atIndex:0];
        [enc dispatchThreads:MTLSizeMake(1,1,1) threadsPerThreadgroup:MTLSizeMake(1,1,1)]; }
      [enc endEncoding]; [cb commit]; [cb waitUntilCompleted];
      printf("metal_compile_and_run %s result=%g\n", ps ? "ok" : [[e description] UTF8String], *(float *)b.contents); }
    // Keychain lock state, without reading any item.
    for (int i = 1; i < argc; i++) { SecKeychainRef kc = NULL; SecKeychainStatus st = 0;
      OSStatus o = SecKeychainOpen(argv[i], &kc); if (o == 0) o = SecKeychainGetStatus(kc, &st);
      printf("keychain %s status=%d unlocked=%d\n", argv[i], (int)o, !!(st & kSecUnlockStateStatus)); }
  }
  return 0;
}
