#include <stdint.h>

#ifdef _WIN32
#include <io.h>
#include <stdlib.h>
#include <windows.h>

static void ignore_invalid_descriptor(const wchar_t *expression, const wchar_t *function,
                                      const wchar_t *file, unsigned int line, uintptr_t reserved)
{
    (void)expression;
    (void)function;
    (void)file;
    (void)line;
    (void)reserved;
}

intptr_t fxserver_duplicate_trace_descriptor(void)
{
    _invalid_parameter_handler previous =
        _set_thread_local_invalid_parameter_handler(ignore_invalid_descriptor);
    intptr_t source = _get_osfhandle(3);
    _set_thread_local_invalid_parameter_handler(previous);
    if (source == -1 || source == -2) {
        return -1;
    }

    HANDLE process = GetCurrentProcess();
    HANDLE target;
    if (!DuplicateHandle(process, (HANDLE)source, process, &target, 0, FALSE, DUPLICATE_SAME_ACCESS)) {
        return -1;
    }
    return (intptr_t)target;
}
#else
#include <fcntl.h>

intptr_t fxserver_duplicate_trace_descriptor(void)
{
    int flags = fcntl(3, F_GETFL);
    if (flags == -1 || (flags & O_ACCMODE) == O_RDONLY) {
        return -1;
    }
    return fcntl(3, F_DUPFD_CLOEXEC, 4);
}
#endif
