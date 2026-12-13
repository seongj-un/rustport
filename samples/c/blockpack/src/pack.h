/* pack: the computing core of blockpack (run-length coding, checksums,
 * block statistics). No input or output here; cli.c and main.c do that. */
#ifndef PACK_H
#define PACK_H

#include <stddef.h>
#include <stdint.h>

/* A packed block: "BPK1", the unpacked length and the Adler-32 of the
 * unpacked bytes (both little-endian), then (count, byte) pairs. */
#define PACK_HEADER 12
#define PACK_FAILED ((size_t)-1)

struct block_stats {
    uint32_t longest_run;
    uint32_t distinct;
    uint32_t zeros;
    uint32_t checksum;
};

uint32_t adler32(const unsigned char *buf, size_t len);
size_t rle_encode(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size);
size_t rle_decode(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size);
size_t pack_block(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size);
size_t unpack_block(const unsigned char *src, size_t src_len, unsigned char *dst, size_t dst_size);
size_t packed_bound(size_t len);
struct block_stats block_stats(const unsigned char *buf, size_t len);
void minmax(const int *vals, size_t count, int *lo, int *hi);
int count_fields(const char *line, char delim);

/* Totals over a run (module state). */
void pack_account(size_t raw, size_t packed);
size_t pack_total_raw(void);
size_t pack_total_packed(void);
uint32_t cached_checksum(const unsigned char *buf, size_t len);

#endif
