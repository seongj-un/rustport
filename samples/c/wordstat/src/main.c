/* wordstat: line, word and byte counts plus a word frequency report. */
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "strbuf.h"
#include "table.h"

struct options {
    long top;
    int keep_case;
    const char *output;
    const char **files;
    int nfiles;
};

struct stats {
    long lines, words, chars, bytes;
};

static const char usage_text[] =
    "usage: wordstat [-c] [-n TOP] [-o FILE] [FILE...]\n"
    "Counts lines, words, chars and bytes and lists the most frequent words.\n"
    "With no FILE, or when FILE is -, reads standard input.\n";

/* ASCII letters and digits; every byte >= 0x80 so UTF-8 text stays in words. */
static int is_word_byte(unsigned char c)
{
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') ||
           (c >= '0' && c <= '9') || c >= 0x80;
}

static int parse_count(const char *s, long *out)
{
    char *end;
    errno = 0;
    long v = strtol(s, &end, 10);
    if (end == s || *end != '\0' || errno == ERANGE || v < 0)
        return -1;
    *out = v;
    return 0;
}

/* If arg is option -s / --long, puts its value (-sVAL, --long=VAL or the
 * next argument) in *val and returns 1; 0 if arg is another option, -1 if
 * the value is missing. */
static int take_value(const char *arg, char s, const char *lng,
                      int argc, char **argv, int *i, const char **val)
{
    size_t n = strlen(lng);

    if (arg[1] == s) {
        if (arg[2] != '\0')
            return *val = arg + 2, 1;
    } else if (strncmp(arg, lng, n) == 0 && (arg[n] == '\0' || arg[n] == '=')) {
        if (arg[n] == '=')
            return *val = arg + n + 1, 1;
    } else {
        return 0;
    }
    if (*i + 1 >= argc)
        return -1;
    *val = argv[++*i];
    return 1;
}

/* Returns 0 to go on, 1 after printing the help, 2 after a usage error. */
static int parse_args(int argc, char **argv, struct options *opt)
{
    const char *val = NULL;
    int i, r, only_files = 0;

    memset(opt, 0, sizeof *opt);
    opt->top = 10;
    opt->files = xmalloc((size_t)argc * sizeof *opt->files);

    for (i = 1; i < argc; i++) {
        const char *arg = argv[i];
        if (only_files || arg[0] != '-' || arg[1] == '\0') {
            opt->files[opt->nfiles++] = arg;
        } else if (strcmp(arg, "--") == 0) {
            only_files = 1;
        } else if (strcmp(arg, "-h") == 0 || strcmp(arg, "--help") == 0) {
            fputs(usage_text, stdout);
            return 1;
        } else if (strcmp(arg, "-c") == 0 || strcmp(arg, "--case") == 0) {
            opt->keep_case = 1;
        } else if ((r = take_value(arg, 'o', "--output", argc, argv, &i, &val))) {
            if (r < 0)
                goto missing;
            opt->output = val;
        } else if ((r = take_value(arg, 'n', "--top", argc, argv, &i, &val))) {
            if (r < 0)
                goto missing;
            if (parse_count(val, &opt->top) != 0)
                goto bad_number;
        } else {
            fprintf(stderr, "wordstat: unknown option '%s'\n", arg);
            return 2;
        }
    }
    return 0;

missing:
    fprintf(stderr, "wordstat: option '%s' needs a value\n", argv[i]);
    return 2;
bad_number:
    fprintf(stderr, "wordstat: invalid number '%s'\n", val);
    return 2;
}

static void count_text(const struct strbuf *text, const struct options *opt,
                       struct stats *st, struct table *t, struct strbuf *word)
{
    const char *p = text->data, *end = text->data + text->len;

    st->bytes += (long)text->len;
    for (const char *q = p; q < end; q++) {
        if (*q == '\n')
            st->lines++;
        if (((unsigned char)*q & 0xC0) != 0x80)
            st->chars++;
    }
    if (text->len > 0 && end[-1] != '\n')
        st->lines++;    /* a last line without a newline still counts */

    while (p < end) {
        if (!is_word_byte((unsigned char)*p)) {
            p++;
            continue;
        }
        /* An apostrophe between word bytes joins them: don't, it's. */
        const char *start = p;
        while (p < end && (is_word_byte((unsigned char)*p) ||
                           (*p == '\'' && p + 1 < end &&
                            is_word_byte((unsigned char)p[1]))))
            p++;
        st->words++;

        sb_reset(word);
        sb_append(word, start, (size_t)(p - start));
        if (!opt->keep_case)
            for (char *c = word->data; *c; c++)
                if (*c >= 'A' && *c <= 'Z')
                    *c += 'a' - 'A';
        table_add(t, word->data, word->len);
    }
}

/* Most frequent first; equal counts in byte order of the word. */
static int by_count(const void *a, const void *b)
{
    const struct entry *x = *(const struct entry *const *)a;
    const struct entry *y = *(const struct entry *const *)b;

    if (x->count != y->count)
        return x->count > y->count ? -1 : 1;
    return strcmp(x->word, y->word);
}

static void print_report(const struct stats *st, struct entry **list,
                         size_t n, long top)
{
    printf("lines  %8ld\n", st->lines);
    printf("words  %8ld\n", st->words);
    printf("chars  %8ld\n", st->chars);
    printf("bytes  %8ld\n", st->bytes);
    printf("unique %8zu\n", n);
    if (n == 0 || top == 0)
        return;
    if ((size_t)top > n)
        top = (long)n;

    printf("\nmost frequent (%ld):\n", top);
    for (long i = 0; i < top; i++)
        printf("%4ld. %-12s %5ld %6.2f%%\n", i + 1, list[i]->word,
               list[i]->count, 100.0 * list[i]->count / st->words);
}

static int write_list(const char *path, struct entry **list, size_t n)
{
    FILE *fp = fopen(path, "w");
    if (fp == NULL)
        return -1;
    for (size_t i = 0; i < n; i++)
        fprintf(fp, "%s\t%ld\n", list[i]->word, list[i]->count);
    int bad = ferror(fp);
    if (fclose(fp) != 0)
        bad = 1;
    return bad ? -1 : 0;
}

int main(int argc, char **argv)
{
    struct options opt;
    struct stats st = { 0, 0, 0, 0 };
    struct table words;
    struct strbuf text = STRBUF_INIT, word = STRBUF_INIT;
    struct entry **list = NULL;
    int status = 0;

    int r = parse_args(argc, argv, &opt);
    if (r != 0) {
        free(opt.files);
        return r == 1 ? 0 : 2;
    }
    if (opt.nfiles == 0)
        opt.files[opt.nfiles++] = "-";

    table_init(&words, 16);
    for (int i = 0; i < opt.nfiles; i++) {
        const char *name = opt.files[i];
        int from_stdin = strcmp(name, "-") == 0;
        FILE *fp = from_stdin ? stdin : fopen(name, "rb");
        if (fp == NULL) {
            fprintf(stderr, "wordstat: cannot open '%s'\n", name);
            status = 1;
            goto out;
        }
        sb_reset(&text);
        int err = sb_read_file(&text, fp);
        if (!from_stdin)
            fclose(fp);
        if (err) {
            fprintf(stderr, "wordstat: cannot read '%s'\n", name);
            status = 1;
            goto out;
        }
        count_text(&text, &opt, &st, &words, &word);
    }

    list = table_list(&words);
    qsort(list, words.size, sizeof *list, by_count);
    print_report(&st, list, words.size, opt.top);
    if (opt.output != NULL && write_list(opt.output, list, words.size) != 0) {
        fprintf(stderr, "wordstat: cannot write '%s'\n", opt.output);
        status = 1;
    }

out:
    free(list);
    table_free(&words);
    sb_release(&text);
    sb_release(&word);
    free(opt.files);
    return status;
}
