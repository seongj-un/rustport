/* blockpack: packs files into run-length coded blocks with checksums,
 * unpacks them, and reports block statistics. The commands, settings and
 * files live here and in cli.c; the computing is in pack.c. */
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "cli.h"
#include "pack.h"

/* The generator of the bench command: a fixed sequence, run-heavy bytes. */
static uint32_t g_seed = 12345u;

static uint32_t next_random(void)
{
    g_seed = g_seed * 1103515245u + 12345u;
    return g_seed >> 8;
}

static void gen_data(unsigned char *dst, size_t dst_size)
{
    size_t i = 0;
    while (i < dst_size) {
        uint32_t r = next_random();
        size_t run = 1 + (r % 40);
        unsigned char b = (unsigned char)((r >> 8) % 6 == 0 ? (r >> 16) : 'a' + (r >> 16) % 4);
        for (size_t k = 0; k < run && i < dst_size; k++)
            dst[i++] = b;
    }
}

/* The whole of a file ("-": standard input) in a new buffer. */
static unsigned char *read_all(const char *path, size_t *len)
{
    FILE *f = strcmp(path, "-") == 0 ? stdin : fopen(path, "rb");
    unsigned char *data = NULL;
    size_t used = 0, room = 0;

    if (f == NULL)
        return NULL;
    for (;;) {
        if (used == room) {
            size_t bigger = room ? room * 2 : 4096;
            unsigned char *grown = realloc(data, bigger);
            if (grown == NULL) {
                free(data);
                if (f != stdin)
                    fclose(f);
                errno = ENOMEM;
                return NULL;
            }
            data = grown;
            room = bigger;
        }
        size_t got = fread(data + used, 1, room - used, f);
        used += got;
        if (got == 0)
            break;
    }
    if (ferror(f)) {
        free(data);
        if (f != stdin)
            fclose(f);
        errno = EIO;
        return NULL;
    }
    if (f != stdin)
        fclose(f);
    *len = used;
    return data;
}

static int fail_open(const char *path)
{
    fprintf(stderr, "blockpack: %s: %s\n", path, strerror(errno));
    return 1;
}

static FILE *open_output(void)
{
    if (cli_settings.output == NULL)
        return NULL;
    return fopen(cli_settings.output, "wb");
}

static void print_ratio(size_t raw, size_t packed)
{
    if (raw == 0)
        printf("ratio    -\n");
    else
        printf("ratio    %.3f\n", (double)packed / (double)raw);
}

static int pack_buffer(const unsigned char *data, size_t len, FILE *out)
{
    size_t block = cli_settings.block_size;
    unsigned char *packed = malloc(packed_bound(block));
    size_t blocks = 0;

    if (packed == NULL)
        return 1;
    for (size_t at = 0; at < len; at += block) {
        size_t n = len - at < block ? len - at : block;
        size_t used = pack_block(data + at, n, packed, packed_bound(block));
        if (used == PACK_FAILED) {
            fprintf(stderr, "blockpack: block %zu does not fit\n", blocks);
            free(packed);
            return 1;
        }
        cli_log(1, "block %zu: %zu -> %zu bytes\n", blocks, n, used);
        if (out != NULL)
            fwrite(packed, 1, used, out);
        pack_account(n, used);
        blocks++;
    }
    free(packed);
    printf("blocks   %zu\n", blocks);
    printf("raw      %zu\n", pack_total_raw());
    printf("packed   %zu\n", pack_total_packed());
    print_ratio(pack_total_raw(), pack_total_packed());
    printf("adler32  %08x\n", (unsigned)adler32(data, len));
    return 0;
}

static int cmd_pack(int argc, char **argv)
{
    size_t len = 0;
    unsigned char *data;
    FILE *out;
    int status;

    if (argc != 2)
        return 2;
    data = read_all(argv[1], &len);
    if (data == NULL && errno != 0)
        return fail_open(argv[1]);
    out = open_output();
    if (cli_settings.output != NULL && out == NULL) {
        free(data);
        return fail_open(cli_settings.output);
    }
    status = pack_buffer(data, len, out);
    if (out != NULL)
        fclose(out);
    free(data);
    return status;
}

static int cmd_unpack(int argc, char **argv)
{
    size_t len = 0, at = 0, blocks = 0, total = 0;
    unsigned char *data;
    unsigned char *plain;
    FILE *out;

    if (argc != 2)
        return 2;
    data = read_all(argv[1], &len);
    if (data == NULL && errno != 0)
        return fail_open(argv[1]);
    plain = malloc((size_t)64 << 20);
    out = open_output();
    if (plain == NULL || (cli_settings.output != NULL && out == NULL)) {
        free(data);
        free(plain);
        return fail_open(cli_settings.output ? cli_settings.output : "-");
    }
    while (at < len) {
        size_t body = 0;
        /* A block's length: header plus pairs up to its unpacked size. */
        size_t want = len - at >= PACK_HEADER ? (size_t)data[at + 4] | (size_t)data[at + 5] << 8 |
                                                     (size_t)data[at + 6] << 16 | (size_t)data[at + 7] << 24
                                              : 0;
        size_t covered = 0;
        while (at + PACK_HEADER + body + 1 < len && covered < want) {
            covered += data[at + PACK_HEADER + body];
            body += 2;
        }
        size_t got = unpack_block(data + at, PACK_HEADER + body, plain, (size_t)64 << 20);
        if (got == PACK_FAILED) {
            fprintf(stderr, "blockpack: block %zu is damaged\n", blocks);
            if (out != NULL)
                fclose(out);
            free(data);
            free(plain);
            return 1;
        }
        if (out != NULL)
            fwrite(plain, 1, got, out);
        total += got;
        at += PACK_HEADER + body;
        blocks++;
    }
    printf("blocks   %zu\n", blocks);
    printf("raw      %zu\n", total);
    if (out != NULL)
        fclose(out);
    free(data);
    free(plain);
    return 0;
}

static int cmd_stats(int argc, char **argv)
{
    size_t len = 0;
    unsigned char *data;
    int *runs;
    size_t blocks = 0;
    size_t block = cli_settings.block_size;
    int lo = 0, hi = 0;

    if (argc != 2)
        return 2;
    data = read_all(argv[1], &len);
    if (data == NULL && errno != 0)
        return fail_open(argv[1]);
    runs = malloc(sizeof(int) * (len / block + 1));
    if (runs == NULL) {
        free(data);
        return 1;
    }
    for (size_t at = 0; at < len; at += block) {
        size_t n = len - at < block ? len - at : block;
        struct block_stats s = block_stats(data + at, n);
        printf("block %3zu  run %5u  distinct %3u  zeros %5u  adler32 %08x\n", blocks,
               (unsigned)s.longest_run, (unsigned)s.distinct, (unsigned)s.zeros, (unsigned)s.checksum);
        runs[blocks++] = (int)s.longest_run;
    }
    minmax(runs, blocks, &lo, &hi);
    printf("blocks %zu, longest run from %d to %d\n", blocks, lo, hi);
    free(runs);
    free(data);
    return 0;
}

static int cmd_fields(int argc, char **argv)
{
    size_t len = 0;
    unsigned char *data;
    int lines = 0, total = 0, widest = 0;

    if (argc != 2)
        return 2;
    data = read_all(argv[1], &len);
    if (data == NULL && errno != 0)
        return fail_open(argv[1]);
    for (size_t at = 0; at < len;) {
        size_t end = at;
        while (end < len && data[end] != '\n')
            end++;
        char line[512];
        size_t n = end - at < sizeof line - 1 ? end - at : sizeof line - 1;
        memcpy(line, data + at, n);
        line[n] = '\0';
        int fields = count_fields(line, cli_settings.delim);
        printf("%4d  %.40s\n", fields, line);
        total += fields;
        if (fields > widest)
            widest = fields;
        lines++;
        at = end + 1;
    }
    printf("lines %d, fields %d, widest %d\n", lines, total, widest);
    free(data);
    return 0;
}

static int cmd_bench(int argc, char **argv)
{
    size_t mib;
    unsigned char *data;
    int status;

    if (argc != 2 || cli_parse_size(argv[1], &mib) != 0 || mib > 64)
        return 2;
    data = malloc(mib << 20);
    if (data == NULL)
        return 1;
    gen_data(data, mib << 20);
    status = pack_buffer(data, mib << 20, NULL);
    free(data);
    return status;
}

int main(int argc, char **argv)
{
    int status;

    cli_register("pack", cmd_pack, "pack FILE (- for standard input) into blocks");
    cli_register("unpack", cmd_unpack, "unpack FILE made by pack");
    cli_register("stats", cmd_stats, "run, byte and checksum statistics per block");
    cli_register("fields", cmd_fields, "count DELIM-separated fields per line");
    cli_register("bench", cmd_bench, "pack MIB mebibytes of generated data");
    errno = 0;
    status = cli_dispatch(argc, argv);
    if (status == 2 && argc > 1)
        fprintf(stderr, "blockpack: usage error\n");
    return status;
}
