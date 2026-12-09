#include <string.h>

#include "util.h"

/* Indexed, with a length after it: a mutable slice. */
void fill(int *a, int n)
{
    for (int i = 0; i < n; i++) {
        a[i] = clamp(i, 0, 2);
    }
}

/* Indexed, no length: the model types it. */
int first(int *p)
{
    return p[0] + *(p + 1);
}

/* Walked with ++, a length after it: a mutable slice. */
int total(int *p, int count)
{
    int s = 0;
    while (count-- > 0) {
        s += *p++;
    }
    return s;
}

/* One value written through the pointer: `&mut i32`. */
void put(int *out, int v)
{
    *out = v;
}

/* A project function with a standard name is not the standard one. */
long clock(void)
{
    return 7;
}

/* Passed on to `clear_row` (defined below): an array one call further,
 * known only once `clear_row` is. */
void clear_two(int *rows)
{
    clear_row(rows);
}

/* Passed where `fill` takes a slice: an array, the model types it. */
void clear_row(int *row)
{
    fill(row, 4);
}

/* Given to memset as an array. */
void reset(int *a)
{
    memset(a, 0, 4 * sizeof *a);
}

/* Put in a local pointer, which is indexed. */
int walk(int *a)
{
    int *q = a;
    return q[1];
}

/* One value, though a length name follows: `&mut i32`. */
void add(int *total, int n)
{
    *total += n;
}

/* One struct through `->`, a size name after it: `&mut Rect`. */
void resize(struct rect *r, int size)
{
    r->w = size;
    r->h = size;
}

/* Passed to `put`, which takes one value: still one value here. */
void store(int *slot, int n)
{
    put(slot, n);
}
