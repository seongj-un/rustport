#include <stdio.h>
#include <string.h>

#include "names.h"

/* Names of Rust types the skeleton uses itself. */
typedef enum { OFF, ON } option;
typedef struct {
    int x, y;
} vec;

/* Only read: constants. */
static const char *WORDS[] = {"alpha", "\"b\"\n", "한글", NULL};
static const char *GAPS[4] = {[2] = "two"};
static char *OLD[] = {"o", "p"};
static const char *STEPS[] = {"in", "out"};
/* The second row has no room for a NUL. */
static const char GRID[3][4] = {"ab", "wxyz"};
static char MARKS[][3] = {"x", "yz"};

/* Changed: an element, a row, through a pointer to `const char *`, in a
 * function that declares the table again. */
static const char *SWAP[] = {"left", "right"};
static char BUF[2][4] = {"a", "b"};
static const char *ORDER[] = {"first", "second", NULL};
const char *AGAIN[] = {"once", "twice"};

/* Not literals alone. */
static const char HELLO[] = "hello";
static const char *const MIXED[] = {"stdin", HELLO};
static const char *const CUT[] = {"a\0b"};

static void show(const char *const *items, int n)
{
    for (int i = 0; i < n; i++)
        printf(" %s", items[i]);
    printf("\n");
}

static void change(int i)
{
    const char *left = SWAP[0];
    SWAP[0] = SWAP[1];
    SWAP[1] = left;
    strcpy(BUF[i], "zz");
}

static void again(void)
{
    extern const char *AGAIN[];
    AGAIN[1] = "again";
}

static const char *word(int i)
{
    /* Another variable of the name STEPS. */
    int STEPS = i;
    STEPS++;
    return WORDS[STEPS - 1];
}

static int area(vec v, option o)
{
    return o == ON ? v.x * v.y : 0;
}

static level next(level l)
{
    return l == HIGH ? LOW : (level)(l + 1);
}

int main(int argc, char **argv)
{
    level l = parse_level(argc > 1 ? argv[1] : "mid");
    printf("%s %s %d\n", LEVELS[l], LEVELS[next(l)], (int)(sizeof LEVELS / sizeof LEVELS[0]) - 3);
    show_paint(flip(RED));
    set_unit(1, "km");
    printf("%s %s\n", UNITS[0], UNITS[1]);
    for (int i = 0; WORDS[i]; i++)
        printf("%d:%s ", (int)strlen(WORDS[i]), word(i));
    printf("\n%s %s %s\n", GAPS[0] == NULL ? "none" : GAPS[0], GAPS[2], *(OLD + 1));
    show(STEPS, sizeof(STEPS) / sizeof(*STEPS));
    printf("%s %.4s [%s] %c %s\n", GRID[0], GRID[1], GRID[2], GRID[1][3], MARKS[1]);
    change(1);
    again();
    printf("%s %s %s %s\n", SWAP[0], BUF[0], BUF[1], AGAIN[1]);
    for (const char **p = ORDER; *p; p++)
        printf("%s ", *p);
    vec v = {3, 4};
    printf("%s %s %d\n", MIXED[1], CUT[0], area(v, ON));
    return 0;
}
