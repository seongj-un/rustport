#include "common.h"
#include "calc.h"

int overtime(int minutes)
{
    return minutes > OVERTIME_MIN ? minutes - OVERTIME_MIN : 0;
}

int shift_minutes(int start, int end)
{
    return end - start;
}
