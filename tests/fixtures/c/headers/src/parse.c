#include <stdlib.h>

#include "parse.h"

int parse_hours(const char *s)
{
    return atoi(s);
}

int total_hours(const struct record *list, int count)
{
    int total = 0;
    for (int i = 0; i < count && i < MAX_RECORDS; i++) {
        total += list[i].hours;
    }
    return total;
}
