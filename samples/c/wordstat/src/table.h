#ifndef TABLE_H
#define TABLE_H

#include <stddef.h>

/* One distinct word. The word bytes follow the struct in the same block. */
struct entry {
    struct entry *next;
    long count;
    size_t len;
    char word[];
};

/* Hash table with separate chaining; nbuckets is always a power of two. */
struct table {
    struct entry **buckets;
    size_t nbuckets;
    size_t size;
};

void table_init(struct table *t, size_t nbuckets);
struct entry *table_add(struct table *t, const char *word, size_t len);
struct entry **table_list(const struct table *t);
void table_free(struct table *t);

#endif
