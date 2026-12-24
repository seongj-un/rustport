#include <stdio.h>
#include <string.h>

#include "shop.h"

typedef enum { LOW = 1, HIGH, TOP = 2 } status;
struct entry {
    const char *name;
    int n;
};
typedef struct {
    double y;
    int z;
} point;

/* Tables of numbers and structs: constants. */
static const int days[12] = {31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};
static const item stock[] = {
    {"lamp", 30, OPEN, BACK},
    {.name = "chair", .price = 2 * 45, .shelf = FRONT},
    {"desk", -1 + 200},
};
static const double steps[2][3] = {{0.5, 1}, {1e-3}};
static const item none = {"", 0};
/* Not declared const, never changed. */
static int width = 1 << 3;
static char mark = '\xe9';
/* Changed. */
static int grid[2][3] = {{1, 2, 3}, {4}};
static char title[16] = "none";
static unsigned char seen = 0xff;
static size_t calls;
static int early;
static int early = 3;
static item_order current;
/* Too big for the rules, and more than literals. */
static char pool[70000];
static const size_t sizes[] = {sizeof(int), sizeof(double)};

static int by_price(const item *a, const item *b)
{
    return a->price - b->price;
}

static int by_name(const item *a, const item *b)
{
    return strcmp(a->name, b->name);
}

static int apply(int (*op)(int, int), int a, int b)
{
    calls++;
    return op(a, b);
}

static int add(int a, int b)
{
    return a + b;
}

static int sum(const int *v, int n)
{
    int s = 0;
    for (int i = 0; i < n; i++)
        s += v[i];
    return s;
}

/* `sum` has a slice, which the pointer's C type does not say. */
static int fold(const int *v, int n, int (*f)(const int *, int))
{
    return f(v, n);
}

static int twice(int *p)
{
    int a[4] = {p[0], p[1]};
    return (a[0] + a[1] + a[3]) * 2;
}

static status rank(int n)
{
    return n > 3 ? HIGH : LOW;
}

static int count(const struct entry *e)
{
    return e->n;
}

static double height(point p)
{
    return p.y + p.z;
}

int main(void)
{
    struct { enum { NUM, OP } kind; int value; } token = {OP, 'x'};
    struct entry e = {"b", 7};
    point p = {0.5, 2};
    int two[2] = {1, 2};

    for (int i = 0; i < 3; i++)
        sell(&stock[i], i == HALF - 1 ? PAID | SENT : stock[i].state);
    current = by_price;
    list(current);
    current = by_name;
    list(current);
    printf("%d %d %d %.3f %.3f\n", days[1], fold(days, 12, sum), apply(add, 2, 3), steps[1][0], steps[0][1]);
    printf("[%s] %d %d %d %u\n", none.name, none.price, width, mark, TOP_BIT);
    grid[1][2] = 9;
    strcpy(title, "t");
    seen++;
    early += nsold;
    nsold--;
    pool[69999] = 'z';
    printf("%d %d %s %d %zu %d %d %c\n", grid[1][0] + grid[1][2], grid[0][2], title, seen, calls, early, nsold, pool[69999]);
    printf("%d %d %.1f %d %d %d %zu\n", rank(5), count(&e), height(p), token.kind, token.value, twice(two), sizes[1]);
    printf("%.4f %.4f %.1f\n", tax(1), tax(100), takings);
    return 0;
}
