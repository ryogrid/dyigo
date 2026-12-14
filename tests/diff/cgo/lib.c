#include "lib.h"
#include <pthread.h>
#include "_cgo_export.h"

mixed mixed_twice(mixed m) { m.a *= 2; m.b *= 2; m.c *= 2; m.name[0]++; return m; }
large large_fill(large l, int n) {
	for (int i = 0; i < 300; i++) { l.bytes[i] += n; l.sum += l.bytes[i]; }
	return l;
}
int64_t many(int8_t a, int64_t b, int8_t c, double d, float e, int16_t f, void *g, uint8_t h, int i, int j) {
	return a + 2 * b + 3 * c + (int64_t)(4 * d) + (int64_t)(5 * e) + 6 * f + (g ? 7 : 0) + 8 * h + 9 * i + 10 * j;
}
int table[6] = { 1, 4, 9, 16, 25, 36 };
const char *const greeting = "from C";
int apply(binary f, int a, int b) { return f(a, b); }
int add(int a, int b) { return a + b; }
struct opaque { int v; };
opaque *opaque_new(int v) { opaque *o = malloc(sizeof *o); o->v = v; return o; }
int opaque_get(opaque *o) { int v = o->v; free(o); return v; }
int half(int n) { if (n % 2) { errno = EINVAL; return -1; } return n / 2; }
void store(void **where, void *p) { *where = p; }

static void *run(void *n) {
	struct goMulti_return r = goMulti(*(int *)n, 2.5);
	*(int *)n = r.r0 + (int)r.r1;
	return NULL;
}
int on_thread(int n) {
	pthread_t t[4];
	int v[4], sum = 0;
	for (int i = 0; i < 4; i++) { v[i] = n + i; pthread_create(&t[i], NULL, run, &v[i]); }
	for (int i = 0; i < 4; i++) { pthread_join(t[i], NULL); sum += v[i]; }
	return sum;
}
