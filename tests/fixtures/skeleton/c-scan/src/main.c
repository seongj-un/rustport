#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <sys/types.h>

/* Draws seats. Input: `seats = <n>, seed = <n>`, then a `name: weight` line
 * for each guest. The header is read with scanf, the lines with getline from
 * the same stdin. */

#define MAX_GUESTS 8

struct guest {
    char name[16];
    unsigned weight;
    int seat;
};

static int read_header(int *seats, unsigned *seed)
{
    return scanf("seats = %d , seed = %u", seats, seed) == 2 && *seats > 0;
}

static int parse_guest(const char *line, struct guest *g)
{
    int used = 0;
    if (sscanf(line, " %15[^: ] : %u%n", g->name, &g->weight, &used) != 2)
        return 0;
    return line[used] == '\0';
}

int main(void)
{
    struct guest guests[MAX_GUESTS];
    char *line = NULL;
    size_t cap = 0;
    ssize_t len;
    int seats, count = 0, bad = 0;
    unsigned seed;

    if (!read_header(&seats, &seed)) {
        fprintf(stderr, "bad header, next byte %d\n", getchar());
        return 2;
    }
    srand(seed);
    while (count < MAX_GUESTS && (len = getline(&line, &cap, stdin)) != -1) {
        if (len > 0 && line[len - 1] == '\n')
            line[--len] = '\0';
        if (len == 0)
            continue;
        if (parse_guest(line, &guests[count])) {
            guests[count].seat = rand() % seats + 1;
            count++;
        } else {
            printf("skipped: %s\n", line);
            bad++;
        }
    }
    free(line);
    for (int i = 0; i < count; i++)
        printf("%-15s %4u  seat %d\n", guests[i].name, guests[i].weight, guests[i].seat);
    printf("%d guests, %d skipped, next draw %d\n", count, bad, rand() % 1000);
    return bad > 0;
}
