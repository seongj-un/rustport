#ifndef SHOP_H
#define SHOP_H

/* No type: constants only. The last does not fit an int. */
enum { MAX_ITEMS = 6, NAME_LEN = 8, HALF = MAX_ITEMS / 2, TOP_BIT = 0x80000000 };
/* Combined below: an integer. */
typedef enum { OPEN = 1, PAID = 2, SENT = 4 } marks;
enum shelf { FRONT, BACK };

typedef struct {
    char name[NAME_LEN];
    int price;
    marks state;
    enum shelf shelf;
} item;

/* Every function of this C type is fn(&item, &item) -> i32. */
typedef int (*item_order)(const item *, const item *);

/* Changed by both files. */
extern int nsold;
extern double takings;

int sell(const item *it, marks state);
void list(item_order order);
double tax(double net);

#endif
