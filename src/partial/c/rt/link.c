/* Written by rustport (docs/partial.md "C"); do not edit.
 *
 * The linking code's own part, built into the linked program. Each chosen
 * function's stub calls the Rust core through the bind library; this file
 * counts the calls that went back to the original function and why, and in
 * the comparison build judges every call made both ways. It writes what it
 * counted to a file when the program exits (atexit); a case without that
 * file fails. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

/* The bind library takes and returns `char` as a signed byte. */
_Static_assert((char)-1 < 0, "rustport: build this copy with -fsigned-char");

#define RUSTPORT_FUNCTIONS @COUNT@
#define RUSTPORT_CHECK @CHECK@
#define RUSTPORT_RECORD "@RECORD@"

void __rustport_back(int fn, int status);
void __rustport_judge(int fn, int status, int same, unsigned long long orig_ns,
                      unsigned long long core_ns);
unsigned long long __rustport_now(void);
void *__rustport_copy(const void *p, __SIZE_TYPE__ bytes);
void __rustport_drop(void *copy, const void *p);
int __rustport_eq(const void *a, const void *b, __SIZE_TYPE__ bytes);

static const char *const rustport_ids[RUSTPORT_FUNCTIONS] = {@IDS@};

/* Statuses of the bind library: 0 a value, then these. */
#define RUSTPORT_STATUSES 6
static const char *const rustport_reasons[RUSTPORT_STATUSES] = {
    "value", "panic", "null", "length", "align", "alias"};

static struct {
    unsigned long long calls;
    unsigned long long back[RUSTPORT_STATUSES];
    unsigned long long same, different;
    unsigned long long orig_ns, core_ns;
} rustport_counts[RUSTPORT_FUNCTIONS];

/* A status outside the bind's (never written by it) counts as a panic. */
static int rustport_status(int status)
{
    return status > 0 && status < RUSTPORT_STATUSES ? status : 1;
}

void __rustport_back(int fn, int status)
{
    if (fn < 0 || fn >= RUSTPORT_FUNCTIONS)
        return;
    rustport_counts[fn].calls++;
    rustport_counts[fn].back[rustport_status(status)]++;
}

void __rustport_judge(int fn, int status, int same, unsigned long long orig_ns,
                      unsigned long long core_ns)
{
    if (fn < 0 || fn >= RUSTPORT_FUNCTIONS)
        return;
    if (status != 0) {
        __rustport_back(fn, status);
        return;
    }
    rustport_counts[fn].calls++;
    if (same)
        rustport_counts[fn].same++;
    else
        rustport_counts[fn].different++;
    rustport_counts[fn].orig_ns += orig_ns;
    rustport_counts[fn].core_ns += core_ns;
}

unsigned long long __rustport_now(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (unsigned long long)t.tv_sec * 1000000000ULL + (unsigned long long)t.tv_nsec;
}

/* A copy the core writes into while the original writes the program's own
 * buffer: one per call (a recursive call takes its own), the last one
 * dropped kept for the thread's next call. A program that hands the same
 * large buffer on every call (blockpack's 64 MiB unpack buffer, 90 calls)
 * would otherwise map and fault in fresh pages each time, seconds in all
 * against the case's time limit. The copy's size sits in front of it. */
#define RUSTPORT_HEAD 16
static __thread unsigned char *rustport_spare;
static __thread __SIZE_TYPE__ rustport_spare_bytes;

void *__rustport_copy(const void *p, __SIZE_TYPE__ bytes)
{
    unsigned char *block;
    if (bytes == 0 || p == NULL)
        return (void *)p;
    if (rustport_spare != NULL && rustport_spare_bytes >= bytes) {
        block = rustport_spare;
        rustport_spare = NULL;
    } else {
        if (bytes > (__SIZE_TYPE__)-1 - RUSTPORT_HEAD)
            abort();
        block = malloc(RUSTPORT_HEAD + bytes);
        if (block == NULL)
            abort();
        memcpy(block, &bytes, sizeof bytes);
    }
    memcpy(block + RUSTPORT_HEAD, p, bytes);
    return block + RUSTPORT_HEAD;
}

void __rustport_drop(void *copy, const void *p)
{
    unsigned char *block;
    __SIZE_TYPE__ bytes;
    if (copy == p)
        return;
    block = (unsigned char *)copy - RUSTPORT_HEAD;
    memcpy(&bytes, block, sizeof bytes);
    if (rustport_spare == NULL || rustport_spare_bytes < bytes) {
        free(rustport_spare);
        rustport_spare = block;
        rustport_spare_bytes = bytes;
    } else {
        free(block);
    }
}

int __rustport_eq(const void *a, const void *b, __SIZE_TYPE__ bytes)
{
    return bytes == 0 || memcmp(a, b, bytes) == 0;
}

/* The record, in one write: JSON the comparison reads. Every id is at most
 * 300 bytes and each function's counts fit in 512 more; a record that
 * would not fit is not written (the case fails). */
static char *rustport_text;
static size_t rustport_room, rustport_used;
static int rustport_full;

static void rustport_put(const char *s)
{
    size_t n = strlen(s);
    if (rustport_used + n < rustport_room) {
        memcpy(rustport_text + rustport_used, s, n);
        rustport_used += n;
    } else {
        rustport_full = 1;
    }
}

static void rustport_number(unsigned long long v)
{
    char buf[32];
    snprintf(buf, sizeof buf, "%llu", v);
    rustport_put(buf);
}

#if !RUSTPORT_CHECK
/* `{"<id>": {"<reason>": n, ...}, ...}` of the statuses from..to. */
static void rustport_reasons_of(int from, int to)
{
    int first_fn = 1;
    rustport_put("{");
    for (int fn = 0; fn < RUSTPORT_FUNCTIONS; fn++) {
        int any = 0;
        for (int s = from; s <= to; s++)
            any |= rustport_counts[fn].back[s] != 0;
        if (!any)
            continue;
        rustport_put(first_fn ? "\"" : ", \"");
        first_fn = 0;
        rustport_put(rustport_ids[fn]);
        rustport_put("\": {");
        int first = 1;
        for (int s = from; s <= to; s++) {
            if (rustport_counts[fn].back[s] == 0)
                continue;
            rustport_put(first ? "\"" : ", \"");
            first = 0;
            rustport_put(rustport_reasons[s]);
            rustport_put("\": ");
            rustport_number(rustport_counts[fn].back[s]);
        }
        rustport_put("}");
    }
    rustport_put("}");
}
#endif

static void rustport_write(void)
{
    int fd;
    rustport_room = (size_t)RUSTPORT_FUNCTIONS * 1024 + 256;
    rustport_text = malloc(rustport_room);
    rustport_used = 0;
    if (rustport_text == NULL)
        return;
#if RUSTPORT_CHECK
    rustport_put("{\"functions\": {");
    for (int fn = 0; fn < RUSTPORT_FUNCTIONS; fn++) {
        rustport_put(fn == 0 ? "\"" : ", \"");
        rustport_put(rustport_ids[fn]);
        rustport_put("\": {\"calls\": ");
        rustport_number(rustport_counts[fn].calls);
        rustport_put(", \"same\": ");
        rustport_number(rustport_counts[fn].same);
        rustport_put(", \"different\": ");
        rustport_number(rustport_counts[fn].different);
        rustport_put(", \"panic\": ");
        rustport_number(rustport_counts[fn].back[1]);
        for (int s = 2; s < RUSTPORT_STATUSES; s++) {
            rustport_put(", \"");
            rustport_put(rustport_reasons[s]);
            rustport_put("\": ");
            rustport_number(rustport_counts[fn].back[s]);
        }
        rustport_put(", \"original_ns\": ");
        rustport_number(rustport_counts[fn].orig_ns);
        rustport_put(", \"core_ns\": ");
        rustport_number(rustport_counts[fn].core_ns);
        rustport_put("}");
    }
    rustport_put("}}");
#else
    rustport_put("{\"fallbacks\": ");
    rustport_reasons_of(1, RUSTPORT_STATUSES - 1);
    rustport_put(", \"core_failed\": ");
    rustport_reasons_of(1, 1);
    rustport_put("}");
#endif
    if (rustport_full)
        return;
    fd = open(RUSTPORT_RECORD, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd < 0)
        return;
    if (write(fd, rustport_text, rustport_used) < 0) {
        /* No record is a failed case; nothing else to do. */
    }
    close(fd);
}

__attribute__((constructor)) static void rustport_start(void)
{
    atexit(rustport_write);
}
