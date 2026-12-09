#include "util.h"

/* The file name starts with `-`: given bare, clang would take it for an
 * option and stop. */
int twice(int x)
{
    return 2 * x;
}
