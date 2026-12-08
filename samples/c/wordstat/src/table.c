#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include "strbuf.h"
#include "table.h"

/* 32-bit FNV-1a. */
static uint32_t hash(const char *s, size_t n)
{
    uint32_t h = 2166136261u;
    while (n--) {
        h ^= (unsigned char)*s++;
        h *= 16777619u;
    }
    return h;
}

static struct entry **new_buckets(size_t n)
{
    struct entry **b = xmalloc(n * sizeof *b);
    for (size_t i = 0; i < n; i++)
        b[i] = NULL;
    return b;
}

void table_init(struct table *t, size_t nbuckets)
{
    t->buckets = new_buckets(nbuckets);
    t->nbuckets = nbuckets;
    t->size = 0;
}

/* Doubles the bucket array and relinks every entry into its new chain. */
static void grow(struct table *t)
{
    size_t n = t->nbuckets * 2;
    struct entry **nb = new_buckets(n);

    for (size_t i = 0; i < t->nbuckets; i++) {
        struct entry *e = t->buckets[i], *next;
        for (; e != NULL; e = next) {
            size_t j = hash(e->word, e->len) & (n - 1);
            next = e->next;
            e->next = nb[j];
            nb[j] = e;
        }
    }
    free(t->buckets);
    t->buckets = nb;
    t->nbuckets = n;
}

/* Counts one more occurrence of word, adding it on first sight. */
struct entry *table_add(struct table *t, const char *word, size_t len)
{
    size_t i = hash(word, len) & (t->nbuckets - 1);
    struct entry *e;

    for (e = t->buckets[i]; e != NULL; e = e->next) {
        if (e->len == len && memcmp(e->word, word, len) == 0) {
            e->count++;
            return e;
        }
    }
    if (t->size + 1 > t->nbuckets / 4 * 3) {
        grow(t);
        i = hash(word, len) & (t->nbuckets - 1);
    }
    e = xmalloc(sizeof *e + len + 1);
    memcpy(e->word, word, len);
    e->word[len] = '\0';
    e->len = len;
    e->count = 1;
    e->next = t->buckets[i];
    t->buckets[i] = e;
    t->size++;
    return e;
}

/* New array of pointers to all entries in bucket order; the caller frees
 * the array but not the entries. */
struct entry **table_list(const struct table *t)
{
    struct entry **v = xmalloc(t->size * sizeof *v);
    size_t k = 0;
    for (size_t i = 0; i < t->nbuckets; i++)
        for (struct entry *e = t->buckets[i]; e != NULL; e = e->next)
            v[k++] = e;
    return v;
}

void table_free(struct table *t)
{
    for (size_t i = 0; i < t->nbuckets; i++) {
        struct entry *e = t->buckets[i];
        while (e != NULL) {
            struct entry *next = e->next;
            free(e);
            e = next;
        }
    }
    free(t->buckets);
    t->buckets = NULL;
    t->nbuckets = t->size = 0;
}
