#ifndef TYPES_H
#define TYPES_H

/* A header with no .c of its name: its declarations are its own module.
 * The struct has a pointer field, so the model writes its Rust type. */
struct record {
    char *name;
    int hours;
};

#define MAX_RECORDS 8

#endif
