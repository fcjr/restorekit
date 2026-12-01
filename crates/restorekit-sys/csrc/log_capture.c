/* Bridges idevicerestore's logger to a Rust sink.
 *
 * idevicerestore logs through logger()/print_func, whose callback takes a
 * va_list. Rust can't consume a va_list on stable, so this trampoline formats
 * the message with vsnprintf and hands a finished string to Rust. It also
 * silences idevicerestore's own stdout/stderr writes so our progress UI owns
 * the terminal and the captured lines can be surfaced in error messages. */

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>

#include "log.h"

/* idevicerestore's print threshold (defined in log.c, not exported in log.h). */
extern enum loglevel print_level;

/* Implemented in Rust (restorekit-sys). */
void restorekit_log_capture(int level, const char *msg);

static void restorekit_log_trampoline(enum loglevel level, const char *fmt, va_list ap)
{
	/* Most messages fit in buf. Some are far longer, such as the restore log a
	 * device sends when its restore fails, and they end with what matters. */
	char buf[4096] = "";
	char *msg = buf;
	va_list again;

	va_copy(again, ap);
	int len = vsnprintf(buf, sizeof(buf), fmt, ap);
	if (len >= (int)sizeof(buf)) {
		char *whole = malloc((size_t)len + 1);
		if (whole) {
			vsnprintf(whole, (size_t)len + 1, fmt, again);
			msg = whole;
		}
	}
	va_end(again);

	restorekit_log_capture((int)level, msg);
	if (msg != buf)
		free(msg);
}

void restorekit_install_log_capture(void)
{
	print_level = LL_DEBUG;                          /* let the sink see every passed level */
	logger_set_logfile("NONE");                      /* stop idevicerestore writing to the terminal */
	logger_set_print_func(restorekit_log_trampoline);
}
