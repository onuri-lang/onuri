// The CPU-time wrapper of measure.py (ADR-0054 decision 2): `spawn OUT CMD ARGS...` starts
// CMD with posix_spawnp (no fork-then-exec cost of its own counted), waits for it with wait4 and
// writes to OUT: the program's CPU time in microseconds (user + system), its peak RSS in kB, its
// exit status and the signal that ended it (0 if none). The limits the case runs under are set
// on the wrapper by measure.py and inherited by CMD.
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>

extern char **environ;

int main(int argc, char **argv) {
    if (argc < 3) return 2;
    pid_t pid;
    if (posix_spawnp(&pid, argv[2], NULL, NULL, argv + 2, environ) != 0) return 127;
    int st;
    struct rusage ru;
    if (wait4(pid, &st, 0, &ru) < 0) return 125;
    long us = (ru.ru_utime.tv_sec + ru.ru_stime.tv_sec) * 1000000L + ru.ru_utime.tv_usec +
              ru.ru_stime.tv_usec;
    FILE *f = fopen(argv[1], "w");
    if (!f) return 124;
    fprintf(f, "%ld %ld %d %d\n", us, ru.ru_maxrss, WIFEXITED(st) ? WEXITSTATUS(st) : -1,
            WIFSIGNALED(st) ? WTERMSIG(st) : 0);
    fclose(f);
    return WIFEXITED(st) ? WEXITSTATUS(st) : 1;
}
