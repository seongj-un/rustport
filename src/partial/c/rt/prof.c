/* Written by rustport (docs/partial.md "C"); do not edit.
 *
 * The profiler of `rustport suggest`, built into a copy of the program with
 * `-finstrument-functions`. Each unit registers its functions' addresses
 * with their ids (a constructor rustport appends); every instrumented call
 * enters and exits here. Per function: the calls, and the time from the
 * outermost entry to its exit (callees included, recursion once). Written
 * to a file when the program exits. */
#define _POSIX_C_SOURCE 200809L
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define RUSTPORT_RECORD "@RECORD@"
#define NOI __attribute__((no_instrument_function))

struct rustport_entry {
    uintptr_t addr;
    const char *id;
    unsigned long long calls, total_ns, start_ns;
    unsigned depth;
};

static struct rustport_entry *rustport_table;
static size_t rustport_cap, rustport_used;
static unsigned long long rustport_began;

NOI void __rustport_prof_add(void (*fn)(void), const char *id);
NOI void __cyg_profile_func_enter(void *fn, void *site);
NOI void __cyg_profile_func_exit(void *fn, void *site);

NOI static unsigned long long rustport_now(void)
{
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (unsigned long long)t.tv_sec * 1000000000ULL + (unsigned long long)t.tv_nsec;
}

NOI static size_t rustport_slot(uintptr_t addr, size_t cap)
{
    return (size_t)((addr >> 4) * 0x9E3779B97F4A7C15ULL) & (cap - 1);
}

NOI static struct rustport_entry *rustport_find(uintptr_t addr)
{
    size_t i;
    if (rustport_cap == 0)
        return NULL;
    i = rustport_slot(addr, rustport_cap);
    while (rustport_table[i].addr != 0) {
        if (rustport_table[i].addr == addr)
            return &rustport_table[i];
        i = (i + 1) & (rustport_cap - 1);
    }
    return NULL;
}

NOI static void rustport_insert(struct rustport_entry *table, size_t cap, struct rustport_entry e)
{
    size_t i = rustport_slot(e.addr, cap);
    while (table[i].addr != 0 && table[i].addr != e.addr)
        i = (i + 1) & (cap - 1);
    table[i] = e;
}

NOI void __rustport_prof_add(void (*fn)(void), const char *id)
{
    struct rustport_entry e = {(uintptr_t)fn, id, 0, 0, 0, 0};
    if (e.addr == 0 || rustport_find(e.addr) != NULL)
        return;
    if ((rustport_used + 1) * 2 > rustport_cap) {
        size_t cap = rustport_cap ? rustport_cap * 2 : 64;
        struct rustport_entry *table = calloc(cap, sizeof *table);
        if (table == NULL)
            return;
        for (size_t i = 0; i < rustport_cap; i++) {
            if (rustport_table[i].addr != 0)
                rustport_insert(table, cap, rustport_table[i]);
        }
        free(rustport_table);
        rustport_table = table;
        rustport_cap = cap;
    }
    rustport_insert(rustport_table, rustport_cap, e);
    rustport_used++;
}

NOI void __cyg_profile_func_enter(void *fn, void *site)
{
    struct rustport_entry *e = rustport_find((uintptr_t)fn);
    (void)site;
    if (e == NULL)
        return;
    e->calls++;
    if (e->depth++ == 0)
        e->start_ns = rustport_now();
}

NOI void __cyg_profile_func_exit(void *fn, void *site)
{
    struct rustport_entry *e = rustport_find((uintptr_t)fn);
    (void)site;
    if (e == NULL || e->depth == 0)
        return;
    if (--e->depth == 0)
        e->total_ns += rustport_now() - e->start_ns;
}

NOI static void rustport_write(void)
{
    size_t room = 256 + rustport_used * 160;
    char *text = malloc(room);
    size_t used = 0;
    int fd;
    if (text == NULL)
        return;
    used += (size_t)snprintf(text + used, room - used, "{\"wall_ns\": %llu, \"functions\": [",
                             rustport_now() - rustport_began);
    int first = 1;
    for (size_t i = 0; i < rustport_cap && used < room; i++) {
        struct rustport_entry *e = &rustport_table[i];
        if (e->addr == 0 || strlen(e->id) > 100)
            continue;
        used += (size_t)snprintf(text + used, room - used,
                                 "%s{\"id\": \"%s\", \"calls\": %llu, \"total_ns\": %llu}",
                                 first ? "" : ", ", e->id, e->calls, e->total_ns);
        first = 0;
    }
    if (used >= room) {
        free(text);
        return;
    }
    used += (size_t)snprintf(text + used, room - used, "]}");
    fd = open(RUSTPORT_RECORD, O_WRONLY | O_CREAT | O_EXCL, 0600);
    if (fd >= 0) {
        if (write(fd, text, used < room ? used : room - 1) < 0) {
            /* No record: the case shows as unprofiled. */
        }
        close(fd);
    }
    free(text);
}

__attribute__((constructor, no_instrument_function)) static void rustport_start(void)
{
    rustport_began = rustport_now();
    atexit(rustport_write);
}
