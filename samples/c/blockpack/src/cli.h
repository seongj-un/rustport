/* cli: a small command framework (a registry of commands, global
 * settings, logging and argument helpers), in the manner of a CLI
 * library the program builds on. */
#ifndef CLI_H
#define CLI_H

#include <stddef.h>
#include <stdio.h>

struct cli_settings {
    int verbose;
    size_t block_size;
    char delim;
    const char *output;
};

extern struct cli_settings cli_settings;

typedef int (*cli_command)(int argc, char **argv);

void cli_register(const char *name, cli_command run, const char *help);
int cli_dispatch(int argc, char **argv);
void cli_usage(FILE *out);
void cli_log(int level, const char *fmt, ...);
int cli_parse_size(const char *text, size_t *out);
int cli_take_options(int argc, char **argv, int *first);

#endif
