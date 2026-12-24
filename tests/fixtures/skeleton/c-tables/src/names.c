#include <stdio.h>
#include <string.h>

#include "names.h"

/* Read by main.c too, changed nowhere; the order here is not the array's. */
const char *LEVELS[] = {[HIGH] = "high", [LOW] = "low", [MID] = "mid"};
/* Read in main.c, changed here. */
const char *UNITS[] = {"mm", "cm"};
static const char *const COLORS[] = {"red", "green"};

level parse_level(const char *text)
{
    for (int i = 0; i < LEVELS_LEN; i++)
        if (strcmp(text, LEVELS[i]) == 0)
            return (level)i;
    return LOW;
}

color flip(color c)
{
    return c == RED ? GREEN : RED;
}

void show_paint(paint p)
{
    printf("paint %d %s\n", p, COLORS[p - RED]);
}

void set_unit(int i, const char *name)
{
    UNITS[i] = name;
}
