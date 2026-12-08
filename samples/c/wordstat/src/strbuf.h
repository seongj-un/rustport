#ifndef STRBUF_H
#define STRBUF_H

#include <stddef.h>
#include <stdio.h>

/* Growable byte buffer; data stays NUL-terminated once something is added. */
struct strbuf {
    char *data;
    size_t len;
    size_t cap;
};

#define STRBUF_INIT { NULL, 0, 0 }

void sb_append(struct strbuf *sb, const char *s, size_t n);
int sb_read_file(struct strbuf *sb, FILE *fp);
void sb_reset(struct strbuf *sb);
void sb_release(struct strbuf *sb);

/* Allocation helpers for the whole program; they never return NULL. */
void *xmalloc(size_t n);
void *xrealloc(void *p, size_t n);

#endif
