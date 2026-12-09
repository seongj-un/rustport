#include <stdio.h>
#include <stdlib.h>

#include "util.h"

/* The file name starts with `@`: clang and c2rust must read it as a file,
 * not as a response file. */
int main(void)
{
    int v[4];
    arg a = { 3 };
    fill(v, 4);
    put(&a.value, clamp(a.value, 0, 9));
    srand(1);
    printf("%d %d %d %ld %d\n", first(v), total(v, 4), a.value, clock(), rand() % 1);
    return 0;
}
