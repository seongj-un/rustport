/* Prints what the C library's bsearch does in every table of up to 64
 * numbers with one run of keys, or none, and in tables that are not sorted:
 * the other side of the test `bsearch_by_finds_what_the_c_library_finds`
 * (tests.rs), which builds it with cc. A line has the elements it compared,
 * in order, and the one it found, or -1. */
#include <stdio.h>
#include <stdlib.h>

static int table[64];

static int by_number(const void *key, const void *element)
{
    const int *e = element;
    printf("%d ", (int)(e - table));
    return *(const int *)key - *e;
}

static void find(int key, int n)
{
    const int *hit = bsearch(&key, table, (size_t)n, sizeof *table, by_number);
    printf("= %d\n", hit ? (int)(hit - table) : -1);
}

int main(void)
{
    for (int n = 0; n <= 64; n++)
        for (int from = 0; from <= n; from++)
            for (int to = from; to <= n; to++) {
                for (int i = 0; i < n; i++)
                    table[i] = i < from ? 0 : i < to ? 1 : 2;
                find(1, n);
            }
    for (int n = 1; n <= 64; n++)
        for (int key = 0; key < n; key++) {
            for (int i = 0; i < n; i++)
                table[i] = i * 7 % n;
            find(key, n);
        }
    return 0;
}
