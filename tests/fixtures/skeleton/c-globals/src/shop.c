#include <stdio.h>
#include <string.h>

#include "shop.h"

/* main.c has a `status`, a `struct entry` and a `point` of its own. */
typedef enum { EMPTY, PARTLY, FULL } status;
struct entry {
    int id;
    double cost;
};
typedef struct {
    int row;
} point;

int nsold = 0;
double takings;
static item sold[MAX_ITEMS];
static struct entry last = {-1, 0.5};
static status now = EMPTY;
static float rate = 0.1f;

static status level(int n)
{
    return n == 0 ? EMPTY : n < MAX_ITEMS ? PARTLY : FULL;
}

static double cost(struct entry e)
{
    return e.cost * e.id;
}

static int row_of(point p)
{
    return p.row / HALF;
}

int sell(const item *it, marks state)
{
    if (nsold == MAX_ITEMS)
        return 0;
    sold[nsold] = *it;
    sold[nsold].state = state | OPEN;
    last.id = nsold++;
    last.cost += it->price;
    takings += it->price;
    now = level(nsold);
    return 1;
}

void list(item_order order)
{
    int best = 0;
    for (int i = 1; i < nsold; i++)
        if (order(&sold[i], &sold[best]) < 0)
            best = i;
    point p = {nsold};
    printf("%d sold, level %d, best %s, last %.1f, row %d\n", nsold, now, sold[best].name, cost(last), row_of(p));
    for (int i = 0; i < nsold; i++)
        printf("  %-7s %3d %d %d\n", sold[i].name, sold[i].price, sold[i].state, sold[i].shelf);
}

double tax(double net)
{
    rate *= 2;
    return net * rate;
}
