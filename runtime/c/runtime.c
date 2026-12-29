/*
 * runtime.c — the C runtime as one file, which is how it is compiled.
 *
 * @KI-283: compiled apart, no file could inline another's functions, and
 * nearly all of them call rc.c's flux_dup and flux_drop. A new file of the
 * runtime is added here. Its static functions and macros share one scope with
 * the rest, so their names must differ from the other files'.
 */

/* glibc settles what its headers declare at the first include, so the request
 * tasks.c makes for `syscall` has to come before every file. It covers the
 * POSIX level flux_rt.c and event.c ask for. */
#if defined(__linux__) && !defined(_DEFAULT_SOURCE)
#define _DEFAULT_SOURCE
#endif

#include "rc.c"
#include "string.c"
#include "hamt.c"
#include "effects.c"
#include "array.c"
#include "tcp.c"
#include "json.c"
#include "sha256.c"
#include "tape.c"

/* These include windows.h, whose macros the files above never see. */
#include "flux_rt.c"
#include "tasks.c"
#include "channel.c"
#include "event.c"
