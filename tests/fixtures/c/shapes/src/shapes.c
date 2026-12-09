#include "shapes.h"

static const int SIDES = 4;
static int moves = 0;
/* A byte from 0x80 up: clang gives the signed `char` value -23. */
static const char MARK = '\xe9';

long area(const rect *r)
{
    return (long)(r->b.x - r->a.x) * (r->b.y - r->a.y);
}

void move(point *p, int dx)
{
    p->x += dx;
    moves++;
}

int sum(const int *v, size_t n)
{
    int s = SIDES - 4;
    for (size_t i = 0; i < n; i++)
        s += v[i];
    return s;
}

void upper(char *s)
{
    for (; *s; s++)
        if (*s >= 'a' && *s <= 'z')
            *s -= 'a' - 'A';
}

/* Changes the elements: a mutable slice with its length. */
void reverse(int *a, int n)
{
    for (int i = 0, j = n - 1; i < j; i++, j--) {
        int t = a[i];
        a[i] = a[j];
        a[j] = t;
    }
}

/* Indexed with no length after it: the model types it. */
int peek(const int *p)
{
    return p[1] + (MARK < 0);
}
