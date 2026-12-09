#ifndef PARSE_H
#define PARSE_H

#include "types.h"

int parse_hours(const char *s);
int total_hours(const struct record *list, int count);

#endif
