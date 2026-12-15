#include <stdint.h>
#ifdef _WIN32
#include <windows.h>
uint64_t fxserver_thread_cpu_ns(void)
{
    FILETIME creation, exit_time, kernel, user;
    if (!GetThreadTimes(GetCurrentThread(), &creation, &exit_time, &kernel, &user)) {
        return 0;
    }
    uint64_t k = ((uint64_t)kernel.dwHighDateTime << 32) | kernel.dwLowDateTime;
    uint64_t u = ((uint64_t)user.dwHighDateTime << 32) | user.dwLowDateTime;
    return (k + u) * 100;
}
#else
#include <time.h>
uint64_t fxserver_thread_cpu_ns(void)
{
#ifdef CLOCK_THREAD_CPUTIME_ID
    struct timespec time;
    if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &time) == 0) {
        return (uint64_t)time.tv_sec * 1000000000 + time.tv_nsec;
    }
#endif
    return 0;
}
#endif
