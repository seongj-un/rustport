#include <stdio.h>

/* common.h only through calc.h. */
#include "calc.h"

int main(void)
{
    int minutes = shift_minutes(540, 1080);
    printf("%s %d\n", LABEL, overtime(minutes));
    return 0;
}
