#include <stdio.h>

#include "shapes.h"

int main(void)
{
    rect r = { ORIGIN, { 2, 3 } };
    int v[] = { 1, 2, 3 };
    move(&r.b, 1);
    printf("%ld %d %d\n", area(&r), sum(v, 3), GREEN);
    return 0;
}
