#include <stdlib.h>
#include <string.h>

#include "strbuf.h"

void *xrealloc(void *p, size_t n)
{
    void *q = realloc(p, n ? n : 1);
    if (q == NULL) {
        fputs("wordstat: out of memory\n", stderr);
        exit(1);
    }
    return q;
}

void *xmalloc(size_t n)
{
    return xrealloc(NULL, n);
}

/* Makes room for `extra` more bytes plus the terminating NUL. */
static void sb_grow(struct strbuf *sb, size_t extra)
{
    size_t want = sb->len + extra + 1;
    if (want <= sb->cap)
        return;
    size_t cap = sb->cap ? sb->cap : 64;
    while (cap < want)
        cap *= 2;
    sb->data = xrealloc(sb->data, cap);
    sb->cap = cap;
}

void sb_append(struct strbuf *sb, const char *s, size_t n)
{
    sb_grow(sb, n);
    memcpy(sb->data + sb->len, s, n);
    sb->len += n;
    sb->data[sb->len] = '\0';
}

/* Appends the rest of fp. Returns 0 at end of file, -1 on a read error. */
int sb_read_file(struct strbuf *sb, FILE *fp)
{
    for (;;) {
        sb_grow(sb, 4096);
        size_t n = fread(sb->data + sb->len, 1, sb->cap - sb->len - 1, fp);
        sb->len += n;
        sb->data[sb->len] = '\0';
        if (n == 0)
            return ferror(fp) ? -1 : 0;
    }
}

void sb_reset(struct strbuf *sb)
{
    sb->len = 0;
    if (sb->data)
        sb->data[0] = '\0';
}

void sb_release(struct strbuf *sb)
{
    free(sb->data);
    sb->data = NULL;
    sb->len = sb->cap = 0;
}
