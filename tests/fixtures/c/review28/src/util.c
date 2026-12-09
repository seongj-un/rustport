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
