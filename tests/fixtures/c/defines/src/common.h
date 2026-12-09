#ifndef COMMON_H
#define COMMON_H

/* Constants and prototypes only: no struct and no function body, so the
 * frontend makes no module of it. Its values still belong in the prompts
 * of every module that includes it, directly or through calc.h. */
#define OVERTIME_MIN 480
#define LABEL "over"

int overtime(int minutes);

#endif
