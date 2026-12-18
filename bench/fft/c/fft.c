/* fft.c: the same benchmark as ../main.go, in C99, for comparison with a C compiler.
 *
 * Same algorithms (radix-2 FFT on interleaved complex doubles and on split real/imaginary arrays), same signal, sizes, repetitions
 * and checks. The noise comes from splitmix64 and Box-Muller instead of Go's PCG and ziggurat, so the numbers differ from the Go
 * program's but follow the same distribution; the strongest bins are the same. Times are printed in the Go program's format.
 */
#include <complex.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef struct {
    int n;
    int32_t *rev;
    double complex *twiddle; /* exp(-2πik/n), k < n/2 */
    double *wre, *wim;
} plan;

static plan *new_plan(int n) {
    plan *p = malloc(sizeof *p);
    int bits = 0;
    while ((1 << bits) < n) bits++;
    p->n = n;
    p->rev = malloc(n * sizeof *p->rev);
    p->twiddle = malloc(n / 2 * sizeof *p->twiddle);
    p->wre = malloc(n / 2 * sizeof *p->wre);
    p->wim = malloc(n / 2 * sizeof *p->wim);
    for (int i = 0; i < n; i++) {
        int r = 0;
        for (int b = 0; b < bits; b++)
            if (i >> b & 1) r |= 1 << (bits - 1 - b);
        p->rev[i] = r;
    }
    for (int k = 0; k < n / 2; k++) {
        double a = -2 * M_PI * k / n;
        p->twiddle[k] = cos(a) + I * sin(a);
        p->wre[k] = cos(a);
        p->wim[k] = sin(a);
    }
    return p;
}

static void transform(const plan *p, double complex *x, int inverse) {
    int n = p->n;
    for (int i = 0; i < n; i++) {
        int r = p->rev[i];
        if (r > i) {
            double complex t = x[i];
            x[i] = x[r];
            x[r] = t;
        }
    }
    for (int size = 2; size <= n; size <<= 1) {
        int half = size / 2, step = n / size;
        for (int start = 0; start < n; start += size) {
            for (int k = 0; k < half; k++) {
                double complex w = p->twiddle[k * step];
                if (inverse) w = conj(w);
                double complex a = x[start + k], b = x[start + k + half] * w;
                x[start + k] = a + b;
                x[start + k + half] = a - b;
            }
        }
    }
}

static void transform_split(const plan *p, double *re, double *im, int inverse) {
    int n = p->n;
    for (int i = 0; i < n; i++) {
        int r = p->rev[i];
        if (r > i) {
            double t = re[i]; re[i] = re[r]; re[r] = t;
            t = im[i]; im[i] = im[r]; im[r] = t;
        }
    }
    double sign = inverse ? -1 : 1;
    for (int size = 2; size <= n; size <<= 1) {
        int half = size / 2, step = n / size;
        for (int start = 0; start < n; start += size) {
            double *ar = re + start, *ai = im + start, *br = re + start + half, *bi = im + start + half;
            for (int k = 0; k < half; k++) {
                double wr = p->wre[k * step], wi = sign * p->wim[k * step];
                double tr = br[k] * wr - bi[k] * wi;
                double ti = br[k] * wi + bi[k] * wr;
                br[k] = ar[k] - tr; bi[k] = ai[k] - ti;
                ar[k] = ar[k] + tr; ai[k] = ai[k] + ti;
            }
        }
    }
}

static uint64_t rng;
static double uniform(void) { /* splitmix64, 53 bits in (0, 1) */
    uint64_t z = (rng += 0x9e3779b97f4a7c15);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9;
    z = (z ^ (z >> 27)) * 0x94d049bb133111eb;
    z ^= z >> 31;
    return ((z >> 11) + 0.5) / 9007199254740992.0;
}
static double normal(void) { return sqrt(-2 * log(uniform())) * cos(2 * M_PI * uniform()); }

static void signal(double complex *x, int n) {
    rng = (uint64_t)n;
    for (int i = 0; i < n; i++) {
        double t = (double)i / n;
        double v = sin(2 * M_PI * 50 * t) + 0.5 * sin(2 * M_PI * 120 * t + 0.3) + 0.25 * cos(2 * M_PI * (n / 8.0) * t);
        double re = v + 0.5 * normal();
        x[i] = re + I * (0.5 * normal());
    }
}

static double energy(const double complex *x, int n) {
    double e = 0;
    for (int i = 0; i < n; i++) e += creal(x[i]) * creal(x[i]) + cimag(x[i]) * cimag(x[i]);
    return e;
}

static const double complex *by_mag;
static int cmp_mag(const void *a, const void *b) {
    double x = cabs(by_mag[*(const int *)a]), y = cabs(by_mag[*(const int *)b]);
    return x > y ? -1 : x < y ? 1 : *(const int *)a - *(const int *)b;
}
static int cmp_int(const void *a, const void *b) { return *(const int *)a - *(const int *)b; }

static double now(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return ts.tv_sec + ts.tv_nsec * 1e-9;
}

static double sink;

/* Runs one case; returns the seconds spent in the timed loop. */
static double run(int logn, int reps, int split, int timing) {
    int n = 1 << logn;
    plan *p = new_plan(n);
    double complex *orig = malloc(n * sizeof *orig), *x = malloc(n * sizeof *x), *spec = malloc(n * sizeof *spec);
    double *re = malloc(n * sizeof *re), *im = malloc(n * sizeof *im);
    signal(orig, n);
#define LOAD() do { if (split) for (int i = 0; i < n; i++) re[i] = creal(orig[i]), im[i] = cimag(orig[i]); \
                    else memcpy(x, orig, n * sizeof *x); } while (0)
#define STORE() do { if (split) for (int i = 0; i < n; i++) x[i] = re[i] + I * im[i]; } while (0)
#define FFT(inv) do { if (split) transform_split(p, re, im, inv); else transform(p, x, inv); } while (0)
    LOAD();
    FFT(0);
    STORE();
    memcpy(spec, x, n * sizeof *x);
    double parseval = fabs(energy(spec, n) / n - energy(orig, n)) / energy(orig, n);
    FFT(1);
    STORE();
    double maxerr = 0;
    for (int i = 0; i < n; i++) maxerr = fmax(maxerr, cabs(x[i] / n - orig[i]));
    LOAD();
    double t0 = now();
    for (int r = 0; r < reps; r++) {
        FFT(0);
        FFT(1);
        double s = 1.0 / n;
        if (split)
            for (int i = 0; i < n; i++) re[i] *= s, im[i] *= s;
        else
            for (int i = 0; i < n; i++) x[i] *= s;
    }
    double el = now() - t0;
    STORE();
    sink += energy(x, n);
    int *idx = malloc(n * sizeof *idx);
    for (int i = 0; i < n; i++) idx[i] = i;
    by_mag = spec;
    qsort(idx, n, sizeof *idx, cmp_mag);
    qsort(idx, 6, sizeof *idx, cmp_int);
    printf("%-10s n=2^%-2d err=%.1e parseval=%.1e peaks=[%d %d %d %d %d %d]", split ? "split" : "complex128", logn, maxerr, parseval,
           idx[0], idx[1], idx[2], idx[3], idx[4], idx[5]);
    if (timing) printf(" reps=%d per_fft=%.3fµs", reps, el / (2.0 * reps) * 1e6);
    printf("\n");
    if (maxerr > 1e-9 || parseval > 1e-9) {
        fprintf(stderr, "FAIL: inaccurate transform\n");
        exit(1);
    }
    free(idx); free(orig); free(x); free(spec); free(re); free(im);
    return el;
}

int main(int argc, char **argv) {
    int timing = !(argc > 1 && strcmp(argv[1], "-time=false") == 0);
    static const int cases[][2] = {{10, 20000}, {14, 1000}, {18, 40}, {20, 8}};
    double total = 0;
    for (int split = 0; split < 2; split++)
        for (int c = 0; c < 4; c++) total += run(cases[c][0], cases[c][1], split, timing);
    if (timing) printf("total %.6fs (energy after the timed loops %.3e)\n", total, sink);
    return 0;
}
