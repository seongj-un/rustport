#include "shapes.h"

static const int SIDES = 4;
static int moves = 0;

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
