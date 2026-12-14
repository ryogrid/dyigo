#include "calls.h"
#include <time.h>
#include "_cgo_export.h"

int recurse(int n) { return goRecurse(n); }
void call_panic(int n) { goPanic(n); }
int call_strings(void) {
	char text[] = "C text", data[] = { 1, 2, 3 };
	GoString s = { text, 6 };
	GoSlice b = { data, 3, 3 };
	GoInterface i = { 0, 0 };
	struct goStrings_return r = goStrings(s, b, i);
	printf("in C: %s\n", r.r1);
	fflush(stdout);
	free(r.r1);
	return (int)r.r0;
}
/* Fails if the sleep is interrupted. */
int sleep_ms(int ms) {
	struct timespec t = { ms / 1000, ms % 1000 * 1000000L };
	return nanosleep(&t, 0);
}
