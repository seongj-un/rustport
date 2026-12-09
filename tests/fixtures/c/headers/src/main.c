#include <stdio.h>

#include "parse.h"
#include "types.h"

int main(void)
{
    struct record list[2] = {{"a", 3}, {"b", 4}};
    printf("%d\n", total_hours(list, 2) + parse_hours("5"));
    return 0;
}
