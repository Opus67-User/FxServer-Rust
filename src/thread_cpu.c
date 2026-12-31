#ifdef _WIN32
#include <windows.h>
#include <intrin.h>
#include <psapi.h>
#include <stdint.h>

static INIT_ONCE measured = INIT_ONCE_STATIC_INIT;
static double ns_per_cycle;

static BOOL CALLBACK measure(PINIT_ONCE once, PVOID parameter, PVOID *context)
{
    LARGE_INTEGER frequency, start, now;
    (void)once;
    (void)parameter;
    (void)context;
    QueryPerformanceFrequency(&frequency);
    QueryPerformanceCounter(&start);
    uint64_t cycles = __rdtsc();
    do {
        QueryPerformanceCounter(&now);
    } while ((now.QuadPart - start.QuadPart) * 500 < frequency.QuadPart);
    cycles = __rdtsc() - cycles;
    ns_per_cycle = (double)(now.QuadPart - start.QuadPart) * 1e9 / frequency.QuadPart / cycles;
    return TRUE;
}

static uint64_t nanoseconds(uint64_t cycles)
{
    InitOnceExecuteOnce(&measured, measure, NULL, NULL);
    return (uint64_t)(cycles * ns_per_cycle);
}

uint64_t fxserver_thread_cpu_ns(void)
{
    ULONG64 cycles;
    return QueryThreadCycleTime(GetCurrentThread(), &cycles) ? nanoseconds(cycles) : 0;
}

int fxserver_process_usage(uint32_t id, uint64_t *cpu_ns, uint64_t *memory)
{
    HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, id);
    if (!process) {
        return 0;
    }
    ULONG64 cycles;
    PROCESS_MEMORY_COUNTERS counters;
    int known = QueryProcessCycleTime(process, &cycles)
        && K32GetProcessMemoryInfo(process, &counters, sizeof(counters));
    CloseHandle(process);
    if (known) {
        *cpu_ns = nanoseconds(cycles);
        *memory = counters.WorkingSetSize;
    }
    return known;
}
#else
#define _GNU_SOURCE
#include <stdint.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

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

int fxserver_process_usage(uint32_t id, uint64_t *cpu_ns, uint64_t *memory)
{
    clockid_t clock;
    struct timespec time;
    if (clock_getcpuclockid((pid_t)id, &clock) != 0 || clock_gettime(clock, &time) != 0) {
        return 0;
    }
    char path[32];
    snprintf(path, sizeof(path), "/proc/%u/statm", (unsigned)id);
    FILE *file = fopen(path, "re");
    if (!file) {
        return 0;
    }
    unsigned long long pages;
    int known = fscanf(file, "%*s %llu", &pages) == 1;
    fclose(file);
    if (known) {
        *cpu_ns = (uint64_t)time.tv_sec * 1000000000 + time.tv_nsec;
        *memory = pages * (uint64_t)sysconf(_SC_PAGESIZE);
    }
    return known;
}
#endif
