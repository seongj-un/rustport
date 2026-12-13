/* cli: command registry, global settings, logging, option parsing. */
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "cli.h"

#define MAX_COMMANDS 16

struct cli_settings cli_settings = {0, 4096, ',', NULL};

static struct {
    const char *name;
    cli_command run;
    const char *help;
} commands[MAX_COMMANDS];
static int command_count;

void cli_register(const char *name, cli_command run, const char *help)
{
    if (command_count < MAX_COMMANDS) {
        commands[command_count].name = name;
        commands[command_count].run = run;
        commands[command_count].help = help;
        command_count++;
    }
}

void cli_usage(FILE *out)
{
    fprintf(out, "usage: blockpack [-v] [-b SIZE] [-d DELIM] [-o FILE] COMMAND [ARG...]\n");
    for (int i = 0; i < command_count; i++)
        fprintf(out, "  %-8s %s\n", commands[i].name, commands[i].help);
}

void cli_log(int level, const char *fmt, ...)
{
    va_list ap;
    if (level > cli_settings.verbose)
        return;
    va_start(ap, fmt);
    vfprintf(stderr, fmt, ap);
    va_end(ap);
}

/* "4096", "4k" or "1m": a positive size, at most 64 MiB. */
int cli_parse_size(const char *text, size_t *out)
{
    size_t value = 0;
    size_t digits = 0;
    const char *p = text;

    while (*p >= '0' && *p <= '9') {
        value = value * 10 + (size_t)(*p - '0');
        if (value > ((size_t)64 << 20))
            return -1;
        digits++;
        p++;
    }
    if (digits == 0)
        return -1;
    if (*p == 'k' || *p == 'K') {
        value <<= 10;
        p++;
    } else if (*p == 'm' || *p == 'M') {
        value <<= 20;
        p++;
    }
    if (*p != '\0' || value == 0 || value > ((size_t)64 << 20))
        return -1;
    *out = value;
    return 0;
}

/* Reads the options before the command into cli_settings; *first is the
 * command's index. Returns 0, or 2 on a usage error. */
int cli_take_options(int argc, char **argv, int *first)
{
    int i = 1;
    while (i < argc && argv[i][0] == '-' && argv[i][1] != '\0') {
        const char *opt = argv[i];
        if (strcmp(opt, "-v") == 0) {
            cli_settings.verbose++;
            i++;
            continue;
        }
        if (i + 1 >= argc)
            return 2;
        if (strcmp(opt, "-b") == 0) {
            if (cli_parse_size(argv[i + 1], &cli_settings.block_size) != 0)
                return 2;
        } else if (strcmp(opt, "-d") == 0) {
            if (strlen(argv[i + 1]) != 1)
                return 2;
            cli_settings.delim = argv[i + 1][0];
        } else if (strcmp(opt, "-o") == 0) {
            cli_settings.output = argv[i + 1];
        } else {
            return 2;
        }
        i += 2;
    }
    *first = i;
    return i < argc ? 0 : 2;
}

int cli_dispatch(int argc, char **argv)
{
    int first;
    if (cli_take_options(argc, argv, &first) != 0) {
        cli_usage(stderr);
        return 2;
    }
    for (int i = 0; i < command_count; i++) {
        if (strcmp(commands[i].name, argv[first]) == 0)
            return commands[i].run(argc - first, argv + first);
    }
    fprintf(stderr, "blockpack: unknown command: %s\n", argv[first]);
    cli_usage(stderr);
    return 2;
}
