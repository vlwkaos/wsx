//! The one Keychain item that holds the secret store (docs/secrets.md "Storage"): service
//! `wsx secrets`, account this wsx's state folder, an access list that names wsxd alone. On
//! Linux the same document is one Secret Service item, through `secret-tool`.
use std::io;
use wsx_core::secret::{account, KEYCHAIN_ENV, SERVICE};
use zeroize::Zeroizing;

/// The item's bytes; none when there is no item yet.
pub(crate) fn read() -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    imp::read(&keychain()?)
}

/// Write the item in place, or make it with wsxd as its only trusted program.
pub(crate) fn write(bytes: &[u8]) -> io::Result<()> {
    imp::write(&keychain()?, bytes)
}

/// Where the item lives: `WSX_SECRET_KEYCHAIN`, else the login keychain. A wsxd inside a
/// sandbox opens only a keychain named by the variable, never the login one: an agent that
/// starts this same binary, which the item trusts, would read every value.
fn keychain() -> io::Result<Option<std::path::PathBuf>> {
    let named = std::env::var_os(KEYCHAIN_ENV)
        .filter(|path| !path.is_empty())
        .map(std::path::PathBuf::from);
    if !crate::peer::self_sandboxed() {
        return Ok(named);
    }
    let Some(path) = named else {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "a sandboxed wsxd does not open the login keychain",
        ));
    };
    // ^ By the file itself: a symlink or a hard link elsewhere to a login keychain is refused too.
    let keychains = real_home().join("Library/Keychains");
    let file = std::fs::metadata(&path).ok();
    let canonical = path.canonicalize().unwrap_or_else(|_| path.clone());
    let login_file = |entry: &std::path::Path| {
        std::fs::metadata(entry)
            .ok()
            .zip(file.as_ref())
            .is_some_and(|(login, file)| {
                use std::os::unix::fs::MetadataExt;
                login.dev() == file.dev() && login.ino() == file.ino()
            })
    };
    let mut known = Vec::new();
    for dir in [keychains.clone()].into_iter().chain(
        std::fs::read_dir(&keychains)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|entry| entry.is_dir()),
    ) {
        known.extend(
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path()),
        );
    }
    if canonical.starts_with(keychains.canonicalize().unwrap_or(keychains))
        || known.iter().any(|entry| login_file(entry))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "a sandboxed wsxd opens no keychain of ~/Library/Keychains",
        ));
    }
    Ok(Some(path))
}

/// The user's home folder from the user database, whatever `HOME` says.
fn real_home() -> std::path::PathBuf {
    // SAFETY: getpwuid returns a pointer into static storage or null; it is read at once.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_dir.is_null() {
            return std::path::PathBuf::from("/nonexistent");
        }
        let dir = std::ffi::CStr::from_ptr((*entry).pw_dir);
        std::path::PathBuf::from(std::ffi::OsStr::from_encoded_bytes_unchecked(
            dir.to_bytes(),
        ))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::{
        ffi::{c_char, c_void, CString},
        os::unix::ffi::OsStrExt,
        path::PathBuf,
        ptr,
    };

    type OSStatus = i32;
    type CFTypeRef = *const c_void;
    const ERR_ITEM_NOT_FOUND: OSStatus = -25300;
    // ^ What a locked keychain answers when no prompt can unlock it: errSecInteractionNotAllowed,
    // errAuthorizationInternal when interaction is off (the test's, and Aqua's, answer), or
    // errSecUserCanceled when macOS turns an unavailable interaction into a cancellation.
    const LOCKED_NO_PROMPT: [OSStatus; 4] = [-25308, -60008, -128, -25293];
    const UTF8: u32 = 0x0800_0100;
    const fn four(code: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*code)
    }

    #[repr(C)]
    struct Attribute {
        tag: u32,
        length: u32,
        data: *mut c_void,
    }

    #[repr(C)]
    struct AttributeList {
        count: u32,
        attr: *mut Attribute,
    }

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        fn SecKeychainOpen(path: *const c_char, keychain: *mut CFTypeRef) -> OSStatus;
        fn SecKeychainCopyDomainDefault(domain: i32, keychain: *mut CFTypeRef) -> OSStatus;
        fn SecKeychainFindGenericPassword(
            keychain: CFTypeRef,
            service_length: u32,
            service: *const c_char,
            account_length: u32,
            account: *const c_char,
            length: *mut u32,
            data: *mut *mut c_void,
            item: *mut CFTypeRef,
        ) -> OSStatus;
        fn SecKeychainItemFreeContent(attributes: *mut c_void, data: *mut c_void) -> OSStatus;
        fn SecKeychainItemModifyAttributesAndData(
            item: CFTypeRef,
            attributes: *const c_void,
            length: u32,
            data: *const c_void,
        ) -> OSStatus;
        fn SecTrustedApplicationCreateFromPath(
            path: *const c_char,
            app: *mut CFTypeRef,
        ) -> OSStatus;
        fn SecAccessCreate(
            descriptor: CFTypeRef,
            trusted: CFTypeRef,
            access: *mut CFTypeRef,
        ) -> OSStatus;
        fn SecKeychainItemCreateFromContent(
            class: u32,
            attributes: *mut AttributeList,
            length: u32,
            data: *const c_void,
            keychain: CFTypeRef,
            access: CFTypeRef,
            item: *mut CFTypeRef,
        ) -> OSStatus;
        fn SecCopyErrorMessageString(status: OSStatus, reserved: *mut c_void) -> CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFTypeArrayCallBacks: c_void;
        fn CFRelease(object: CFTypeRef);
        fn CFStringCreateWithCString(
            allocator: CFTypeRef,
            text: *const c_char,
            encoding: u32,
        ) -> CFTypeRef;
        fn CFStringGetCString(
            text: CFTypeRef,
            buffer: *mut c_char,
            size: isize,
            encoding: u32,
        ) -> bool;
        fn CFArrayCreate(
            allocator: CFTypeRef,
            values: *const CFTypeRef,
            count: isize,
            callbacks: *const c_void,
        ) -> CFTypeRef;
    }

    /// A Core Foundation object, released when dropped.
    struct Owned(CFTypeRef);

    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: an object this module created or copied, released once.
                unsafe { CFRelease(self.0) }
            }
        }
    }

    fn check(status: OSStatus, what: &str) -> io::Result<()> {
        if status == 0 {
            return Ok(());
        }
        // ^ docs/secrets.md "Before a desktop login": a wsxd a boot job started reaches the login
        // keychain locked, and no prompt can show to unlock it or to allow a new wsxd build.
        if LOCKED_NO_PROMPT.contains(&status) {
            return Err(io::Error::other(format!(
                "the Keychain item '{SERVICE}' ({what}): the login keychain is locked until the owner logs in at the desktop (OSStatus {status})"
            )));
        }
        // SAFETY: the message is a new CFString or null; it is read and released here.
        let message = unsafe {
            let text = Owned(SecCopyErrorMessageString(status, ptr::null_mut()));
            let mut buffer = [0 as c_char; 256];
            if !text.0.is_null()
                && CFStringGetCString(text.0, buffer.as_mut_ptr(), buffer.len() as isize, UTF8)
            {
                std::ffi::CStr::from_ptr(buffer.as_ptr())
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::new()
            }
        };
        Err(io::Error::other(format!(
            "the Keychain item '{SERVICE}' ({what}): {message} (OSStatus {status})"
        )))
    }

    fn open(path: &Option<PathBuf>) -> io::Result<Owned> {
        let mut keychain = ptr::null();
        // SAFETY: out-pointers to local storage; the returned keychain is owned.
        let status = unsafe {
            match path {
                Some(path) => {
                    let path = CString::new(path.as_os_str().as_bytes())?;
                    SecKeychainOpen(path.as_ptr(), &mut keychain)
                }
                // ^ kSecPreferencesDomainUser: the login keychain.
                None => SecKeychainCopyDomainDefault(0, &mut keychain),
            }
        };
        let keychain = Owned(keychain);
        check(status, "open the keychain")?;
        Ok(keychain)
    }

    /// The item and its data.
    fn find(keychain: &Owned) -> io::Result<Option<(Owned, Zeroizing<Vec<u8>>)>> {
        let account = account();
        let (mut length, mut data, mut item) = (0u32, ptr::null_mut(), ptr::null());
        // SAFETY: lengths match the buffers; `data` is freed with SecKeychainItemFreeContent
        // after it is copied, `item` is owned.
        unsafe {
            let status = SecKeychainFindGenericPassword(
                keychain.0,
                SERVICE.len() as u32,
                SERVICE.as_ptr().cast(),
                account.len() as u32,
                account.as_ptr().cast(),
                &mut length,
                &mut data,
                &mut item,
            );
            if status == ERR_ITEM_NOT_FOUND {
                return Ok(None);
            }
            let item = Owned(item);
            check(status, "read")?;
            let bytes = Zeroizing::new(
                std::slice::from_raw_parts(data.cast::<u8>(), length as usize).to_vec(),
            );
            // ^ The framework's copy is wiped before it is freed.
            ptr::write_bytes(data.cast::<u8>(), 0, length as usize);
            SecKeychainItemFreeContent(ptr::null_mut(), data);
            Ok(Some((item, bytes)))
        }
    }

    pub(super) fn read(path: &Option<PathBuf>) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(find(&open(path)?)?.map(|(_, bytes)| bytes))
    }

    pub(super) fn write(path: &Option<PathBuf>, bytes: &[u8]) -> io::Result<()> {
        let keychain = open(path)?;
        if let Some((item, _)) = find(&keychain)? {
            // SAFETY: `item` is a live keychain item; `bytes` outlives the call.
            let status = unsafe {
                SecKeychainItemModifyAttributesAndData(
                    item.0,
                    ptr::null(),
                    bytes.len() as u32,
                    bytes.as_ptr().cast(),
                )
            };
            return check(status, "write");
        }
        let exe = std::env::current_exe()?;
        let exe = CString::new(exe.as_os_str().as_bytes())?;
        let label = CString::new(SERVICE)?;
        let account = account();
        // SAFETY: every CF object is owned and released; the attribute list points at
        // buffers that live until the call returns.
        unsafe {
            let mut app = ptr::null();
            check(
                SecTrustedApplicationCreateFromPath(exe.as_ptr(), &mut app),
                "name wsxd as its program",
            )?;
            let app = Owned(app);
            let trusted = Owned(CFArrayCreate(
                ptr::null(),
                &app.0,
                1,
                &kCFTypeArrayCallBacks,
            ));
            let descriptor = Owned(CFStringCreateWithCString(ptr::null(), label.as_ptr(), UTF8));
            let mut access = ptr::null();
            check(
                SecAccessCreate(descriptor.0, trusted.0, &mut access),
                "make its access list",
            )?;
            let access = Owned(access);
            let mut attributes = [
                Attribute {
                    tag: four(b"svce"),
                    length: SERVICE.len() as u32,
                    data: SERVICE.as_ptr() as *mut c_void,
                },
                Attribute {
                    tag: four(b"acct"),
                    length: account.len() as u32,
                    data: account.as_ptr() as *mut c_void,
                },
                Attribute {
                    tag: four(b"labl"),
                    length: SERVICE.len() as u32,
                    data: SERVICE.as_ptr() as *mut c_void,
                },
            ];
            let mut list = AttributeList {
                count: attributes.len() as u32,
                attr: attributes.as_mut_ptr(),
            };
            let mut item = ptr::null();
            let status = SecKeychainItemCreateFromContent(
                four(b"genp"),
                &mut list,
                bytes.len() as u32,
                bytes.as_ptr().cast(),
                keychain.0,
                access.0,
                &mut item,
            );
            let _item = Owned(item);
            check(status, "create")
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use std::{
        io::{Read, Write},
        path::PathBuf,
        process::{Command, Stdio},
    };

    const TOOL: &str = "secret-tool";

    fn tool(args: &[&str]) -> io::Result<std::process::Child> {
        Command::new(TOOL)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("no Secret Service here: {TOOL} (libsecret) does not run: {error}"),
                )
            })
    }

    pub(super) fn read(path: &Option<PathBuf>) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        if path.is_some() {
            return Err(io::Error::other(format!("{KEYCHAIN_ENV} is for macOS")));
        }
        let account = account();
        let mut child = tool(&["lookup", "service", SERVICE, "account", &account])?;
        drop(child.stdin.take());
        let mut bytes = Zeroizing::new(Vec::new());
        child
            .stdout
            .take()
            .expect("piped")
            .read_to_end(&mut bytes)?;
        let mut said = String::new();
        let _ = child
            .stderr
            .take()
            .expect("piped")
            .read_to_string(&mut said);
        let status = child.wait()?;
        match (status.success(), bytes.is_empty(), said.trim().is_empty()) {
            (true, false, _) => Ok(Some(bytes)),
            // ^ Not found: no output and no error. Anything else is an unreadable item, never
            // one to write over.
            (_, true, true) => Ok(None),
            _ => Err(io::Error::other(format!(
                "the Secret Service item '{SERVICE}' cannot be read: {}",
                said.trim()
            ))),
        }
    }

    pub(super) fn write(path: &Option<PathBuf>, bytes: &[u8]) -> io::Result<()> {
        if path.is_some() {
            return Err(io::Error::other(format!("{KEYCHAIN_ENV} is for macOS")));
        }
        let account = account();
        let mut child = tool(&[
            "store", "--label", SERVICE, "service", SERVICE, "account", &account,
        ])?;
        child.stdin.take().expect("piped").write_all(bytes)?;
        if !child.wait()?.success() {
            return Err(io::Error::other(format!(
                "{TOOL} could not store the item '{SERVICE}'"
            )));
        }
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::process::Command;

    extern "C" {
        fn SecKeychainSetUserInteractionAllowed(allowed: u8) -> i32;
    }

    fn security(args: &[&str]) {
        let status = Command::new("/usr/bin/security")
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "security {args:?}: {status}");
    }

    // docs/secrets.md "Before a desktop login": a locked keychain no prompt can open reads as
    // locked until login, and the same item reads once it is unlocked.
    struct Cleanup(String);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = Command::new("/usr/bin/security")
                .args(["delete-keychain", &self.0])
                .output();
        }
    }

    #[test]
    fn a_locked_keychain_reads_as_locked_until_login() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir
            .path()
            .join(format!("wsx-test-{}.keychain-db", std::process::id()));
        let name = path.to_str().unwrap().to_string();
        // ^ Before any Keychain call, so an unattended test run never raises a password dialog.
        // SAFETY: a process-wide flag of the Security framework; this test process shows no UI.
        unsafe { SecKeychainSetUserInteractionAllowed(0) };
        let _cleanup = Cleanup(name.clone());
        security(&["create-keychain", "-p", "pw", &name]);
        let keychain = Some(path.clone());
        super::imp::write(&keychain, b"{}").unwrap();
        security(&["lock-keychain", &name]);
        let error = super::imp::read(&keychain).unwrap_err().to_string();
        assert!(error.contains("locked until the owner logs in"), "{error}");
        security(&["unlock-keychain", "-p", "pw", &name]);
        let bytes = super::imp::read(&keychain).unwrap().unwrap();
        assert_eq!(&bytes[..], b"{}");
    }
}
