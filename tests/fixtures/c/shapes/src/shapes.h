#ifndef SHAPES_H
#define SHAPES_H

#include <stddef.h>

#define ORIGIN { 0, 0 }

typedef struct {
    int x;
    int y;
} point;

typedef struct rect rect;
struct rect {
    point a;
    point b;
};

enum color { RED, GREEN = 5, BLUE };

typedef unsigned long ulong;

long area(const rect *r);
void move(point *p, int dx);
int sum(const int *v, size_t n);
void upper(char *s);
void reverse(int *a, int n);
int peek(const int *p);

#endif
