/* Does ThreadSanitizer run at all on this Mac: a C program with a data race, built by clang. */
#include <pthread.h>
long x;
void *add(void *unused) { for (int i = 0; i < 100000; i++) x++; return 0; }
int main(void) {
    pthread_t a, b;
    pthread_create(&a, 0, add, 0);
    pthread_create(&b, 0, add, 0);
    pthread_join(a, 0);
    pthread_join(b, 0);
    return 0;
}
