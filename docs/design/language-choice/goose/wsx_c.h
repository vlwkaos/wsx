/* The C that cron.goose calls: the local clock. Included after Goose's type
   declarations (goose --include). It returns scalars only: the C name of a
   namespaced Goose struct carries a generated suffix (cron_LocalTime_g4). */
#ifdef __TINYC__
/* goose run compiles with the built-in TinyCC, which has no macOS SDK headers. */
typedef long time_t;
struct tm { int tm_sec, tm_min, tm_hour, tm_mday, tm_mon, tm_year, tm_wday, tm_yday, tm_isdst; long tm_gmtoff; char *tm_zone; };
struct tm *localtime_r(const time_t *, struct tm *);
#else
#include <time.h>
#endif

/* minute | hour << 8 | day of month << 16 | month << 24 | day of week << 32 */
static uint64_t wsx_local_time(int64_t epoch) {
    time_t t = (time_t)epoch;
    struct tm tm = {0};
    localtime_r(&t, &tm);
    return (uint64_t)tm.tm_min | (uint64_t)tm.tm_hour << 8 | (uint64_t)tm.tm_mday << 16
        | (uint64_t)(tm.tm_mon + 1) << 24 | (uint64_t)tm.tm_wday << 32;
}
