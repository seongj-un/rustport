/* Constructs outside the v1 C range, one of each (tests/frontend_c.rs). */
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <unistd.h>

struct flags {
    unsigned a : 1;
    unsigned b : 3;
};

union num {
    int i;
    double d;
};

static int add(int a, int b) { return a + b; }
static int sub(int a, int b) { return a - b; }
static int (*ops[])(int, int) = { add, sub };

static int sum(int n, ...)
{
    va_list ap;
    int s = 0;
    va_start(ap, n);
    for (int i = 0; i < n; i++)
        s += va_arg(ap, int);
    va_end(ap);
    return s;
}

int main(int argc, char **argv)
{
    (void)argv;
    __asm__("nop");
    FILE *f = fopen("x", "r+");
    if (f)
        fclose(f);
    FILE *g = fopen("y", argc > 1 ? "w" : "r");
    if (g)
        fclose(g);
    remove("x");
    rename("y", "z");
    return ops[0](sum(2, 1, 2), argc);
}
