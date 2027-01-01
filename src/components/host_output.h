#pragma once

#include <fcntl.h>
#include <unistd.h>

inline int reserve_output() {
    constexpr int TRACE = 3;
    constexpr int FIRST_FREE = 16;
    const int output = fcntl(STDOUT_FILENO, F_DUPFD_CLOEXEC, FIRST_FREE);
    const int nowhere = open("/dev/null", O_WRONLY);
    if (output < 0 || nowhere < 0 || dup2(STDERR_FILENO, STDOUT_FILENO) < 0) return -1;
    if (nowhere != TRACE && dup2(nowhere, TRACE) < 0) return -1;
    return output;
}
