/* pack: run-length coding, Adler-32 and block statistics over byte
 * buffers. Every buffer comes with its length; output buffers with their
 * size, and a function that would write past it returns PACK_FAILED. */
#include <stdlib.h>
#include <string.h>

#include "pack.h"

#define ADLER_MOD 65521u

static size_t g_total_raw;
static size_t g_total_packed;

uint32_t adler32(const unsigned char *buf, size_t len)
{
    uint32_t a = 1, b = 0;
    for (size_t i = 0; i < len; i++) {
        a = (a + buf[i]) % ADLER_MOD;
        b = (b + a) % ADLER_MOD;
    }
    return (b << 16) | a;
}

/* (count, byte) pairs, runs of at most 255. */
size_t rle_encode(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)
{
    const unsigned char *p = src;
    const unsigned char *end = src + src_len;
    unsigned char *o = dst;
    unsigned char *o_end = dst + dst_size;

    while (p < end) {
        unsigned char b = *p;
        const unsigned char *q = p + 1;
        while (q < end && *q == b && q - p < 255)
            q++;
        if (o_end - o < 2)
            return PACK_FAILED;
        *o++ = (unsigned char)(q - p);
        *o++ = b;
        p = q;
    }
    return (size_t)(o - dst);
}

size_t rle_decode(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)
{
    const unsigned char *p = src;
    const unsigned char *end = src + src_len;
    unsigned char *o = dst;
    size_t room = dst_size;

    if (src_len % 2 != 0)
        return PACK_FAILED;
    while (p < end) {
        size_t count = p[0];
        if (count == 0 || count > room)
            return PACK_FAILED;
        memset(o, p[1], count);
        o += count;
        room -= count;
        p += 2;
    }
    return (size_t)(o - dst);
}

static void put_le32(unsigned char *at, size_t at_size, uint32_t v)
{
    for (size_t i = 0; i < 4 && i < at_size; i++)
        at[i] = (unsigned char)(v >> (8 * i));
}

static uint32_t get_le32(const unsigned char *at, size_t at_size)
{
    uint32_t v = 0;
    for (size_t i = 0; i < 4 && i < at_size; i++)
        v |= (uint32_t)at[i] << (8 * i);
    return v;
}

size_t packed_bound(size_t len)
{
    return PACK_HEADER + 2 * len;
}

size_t pack_block(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)
{
    unsigned char header[PACK_HEADER];
    size_t room = 2 * src_len;
    unsigned char *body;
    size_t used;

    if (dst_size < PACK_HEADER || src_len > 0xffffffffu)
        return PACK_FAILED;
    body = malloc(room + 1);
    if (body == NULL)
        return PACK_FAILED;
    used = rle_encode(src, src_len, body, room);
    if (used == PACK_FAILED || used > dst_size - PACK_HEADER) {
        free(body);
        return PACK_FAILED;
    }
    memcpy(header, "BPK1", 4);
    put_le32(header + 4, 4, (uint32_t)src_len);
    put_le32(header + 8, 4, adler32(src, src_len));
    memcpy(dst, header, PACK_HEADER);
    memcpy(dst + PACK_HEADER, body, used);
    free(body);
    return PACK_HEADER + used;
}

size_t unpack_block(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size)
{
    size_t want;
    size_t got;

    if (src_len < PACK_HEADER || memcmp(src, "BPK1", 4) != 0)
        return PACK_FAILED;
    want = get_le32(src + 4, 4);
    if (want > dst_size)
        return PACK_FAILED;
    got = rle_decode(src + PACK_HEADER, src_len - PACK_HEADER, dst, want);
    if (got != want || adler32(dst, got) != get_le32(src + 8, 4))
        return PACK_FAILED;
    return got;
}

struct block_stats block_stats(const unsigned char *buf, size_t len)
{
    struct block_stats s = {0, 0, 0, 0};
    unsigned char seen[256];
    uint32_t run = 0;

    memset(seen, 0, sizeof seen);
    for (size_t i = 0; i < len; i++) {
        unsigned char b = buf[i];
        if (!seen[b]) {
            seen[b] = 1;
            s.distinct++;
        }
        if (b == 0)
            s.zeros++;
        run = (i > 0 && buf[i - 1] == b) ? run + 1 : 1;
        if (run > s.longest_run)
            s.longest_run = run;
    }
    s.checksum = adler32(buf, len);
    return s;
}

void minmax(const int *vals, size_t count, int *lo, int *hi)
{
    int a = 0, b = 0;
    for (size_t i = 0; i < count; i++) {
        if (i == 0 || vals[i] < a)
            a = vals[i];
        if (i == 0 || vals[i] > b)
            b = vals[i];
    }
    *lo = a;
    *hi = b;
}

int count_fields(const char *line, char delim)
{
    int fields = 1;
    for (const char *p = line; *p != '\0' && *p != '\n'; p++) {
        if (*p == delim)
            fields++;
    }
    return fields;
}

void pack_account(size_t raw, size_t packed)
{
    g_total_raw += raw;
    g_total_packed += packed;
}

size_t pack_total_raw(void)
{
    return g_total_raw;
}

size_t pack_total_packed(void)
{
    return g_total_packed;
}

/* The checksum of the last buffer asked again, kept between calls. */
uint32_t cached_checksum(const unsigned char *buf, size_t len)
{
    static const unsigned char *last_buf;
    static size_t last_len;
    static uint32_t last_sum;

    if (buf != last_buf || len != last_len) {
        last_buf = buf;
        last_len = len;
        last_sum = adler32(buf, len);
    }
    return last_sum;
}
