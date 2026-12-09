#ifndef UTIL_H
#define UTIL_H

/* Copied into every file that includes it: one function in the crate. */
static inline int clamp(int v, int lo, int hi)
{
    return v < lo ? lo : v > hi ? hi : v;
}

/* A C type named like the runtime's `Arg`. */
typedef struct arg {
    int value;
} arg;

struct rect {
    int w;
    int h;
};

void fill(int *a, int n);
int first(int *p);
int total(int *p, int count);
void put(int *out, int v);
long clock(void);
int twice(int x);
void clear_row(int *row);
void clear_two(int *rows);
void reset(int *a);
int walk(int *a);
void add(int *total, int n);
void resize(struct rect *r, int size);
void store(int *slot, int n);

#endif
