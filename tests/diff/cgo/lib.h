#pragma once
#include <errno.h>
#include <complex.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { int8_t a; int64_t b; float c; char name[5]; } mixed;
typedef struct { uint8_t bytes[300]; int64_t sum; } large;
typedef struct { unsigned lo : 3, hi : 5; int after; } bits;
typedef union { int32_t i; float f; uint8_t raw[8]; } any_t;
#pragma pack(push, 1)
typedef struct { char c, d; int32_t unaligned; short s; } packed;
#pragma pack(pop)
enum color { RED, GREEN = 5, BLUE };
typedef enum { SMALL = -2, BIG = 7 } size_kind;
struct node { int value; struct node *next; int type; };
typedef int (*binary)(int, int);
typedef struct opaque opaque;

mixed mixed_twice(mixed m);
large large_fill(large l, int n);
int64_t many(int8_t a, int64_t b, int8_t c, double d, float e, int16_t f, void *g, uint8_t h, int i, int j);
extern int table[6];
extern const char *const greeting;
int apply(binary f, int a, int b);
int add(int a, int b);
opaque *opaque_new(int v);
int opaque_get(opaque *o);
int half(int n);
int from_asm(int n);
int from_cxx(int n);
int on_thread(int n);
void store(void **where, void *p);

/* Exported by Go. */
extern int goSub(int, int);
extern int goHandle(uintptr_t);
extern int goRecurse(int);
