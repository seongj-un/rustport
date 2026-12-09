/* Writes expected.rs: what glibc prints and returns for the inputs the C
 * runtime is tested on (src/skeleton/runtime_c/tests.rs).
 *
 *     cc -std=c11 -O2 -o /tmp/c_expected src/skeleton/runtime_c/c_expected.c -lm
 *     /tmp/c_expected > src/skeleton/runtime_c/expected.rs
 *
 * Build it with the server's gcc and glibc and commit the result; the
 * tests then hold glibc's real output, fixed. It is not part of the
 * runtime that converted crates get. -O2 as the samples are built (issue
 * #35): Ubuntu's gcc then turns on _FORTIFY_SOURCE, and fprintf stays
 * __fprintf_chk instead of becoming fputs (the BUFFERING rows of 'g'). */
#define _GNU_SOURCE
#include <ctype.h>
#include <errno.h>
#include <fcntl.h>
#include <gnu/libc-version.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

/* A Rust byte string literal for `s` (`n` bytes). */
static void rs_bytes(const char *s, size_t n)
{
    putchar('b');
    putchar('"');
    for (size_t i = 0; i < n; i++) {
        unsigned char c = (unsigned char)s[i];
        if (c == '"' || c == '\\')
            printf("\\%c", c);
        else if (c >= 0x20 && c < 0x7f)
            putchar(c);
        else
            printf("\\x%02x", c);
    }
    putchar('"');
}

static void rs_str(const char *s) { rs_bytes(s, strlen(s)); }

/* A Rust f64 literal that reads back as `x`. */
static void rs_f64(double x)
{
    if (isnan(x))
        printf("f64::NAN");
    else if (isinf(x))
        printf(x > 0 ? "f64::INFINITY" : "f64::NEG_INFINITY");
    else
        printf("%.17g_f64", x);
}

/* ---------------------------------------------------------------- printf */

enum kind { I, F, S };
struct fcase {
    const char *fmt;
    enum kind kind;
    long long i;
    double f;
    const char *s;
};

static const struct fcase FORMATS[] = {
    {"%d", I, 42}, {"%d", I, -42}, {"%5d", I, 42}, {"%-5d|", I, 42}, {"%05d", I, -42},
    {"%+d", I, 42}, {"% d", I, 42}, {"%+d", I, -42}, {"%.3d", I, 7}, {"%5.3d", I, -7},
    {"%05.3d", I, 7}, {"%.0d", I, 0}, {"%i", I, -9}, {"%d", I, 2147483647}, {"%d", I, -2147483648LL},
    {"%u", I, 42}, {"%u", I, -1}, {"%lu", I, -1}, {"%ld", I, 9223372036854775807LL},
    {"%ld", I, -9223372036854775807LL - 1}, {"%8ld", I, 1234}, {"%-8ld|", I, -5}, {"%zu", I, 12345},
    {"%8zu", I, 7}, {"%x", I, 255}, {"%X", I, 255}, {"%x", I, -1}, {"%lx", I, -1}, {"%08x", I, 48879},
    {"%o", I, 8}, {"%o", I, 0}, {"%c", I, 'A'}, {"%3c|", I, 'z'}, {"%-3c|", I, 'z'},
    {"%s", S, 0, 0, "hello"}, {"%8s|", S, 0, 0, "abc"}, {"%-8s|", S, 0, 0, "abc"},
    {"%.2s", S, 0, 0, "abc"}, {"%5.1s|", S, 0, 0, "xyz"}, {"%-12s|", S, 0, 0, "\xed\x95\x9c\xea\xb8\x80"},
    {"%s", S, 0, 0, ""}, {"%%", I, 0}, {"100%%", I, 0},
    {"%f", F, 0, 1.5}, {"%f", F, 0, -0.0}, {"%.2f", F, 0, 2.675}, {"%.0f", F, 0, 0.5}, {"%.0f", F, 0, 1.5},
    {"%.0f", F, 0, 2.5}, {"%6.2f", F, 0, 3.14159}, {"%-8.1f|", F, 0, 2.25}, {"%08.2f", F, 0, -1.5},
    {"%+.1f", F, 0, 0.05}, {"% .3f", F, 0, 1.0}, {"%.2f", F, 0, 1e20}, {"%f", F, 0, 1e-7},
    {"%.10f", F, 0, 0.1}, {"%.20f", F, 0, 0.1}, {"%f", F, 0, 123456789.125}, {"%.1f", F, 0, 0.25},
    {"%.1f", F, 0, 0.35}, {"%6.2f%%", F, 0, 33.333}, {"%f", F, 0, 1e300},
    {"%e", F, 0, 12345.678}, {"%e", F, 0, 0.0}, {"%.2e", F, 0, -0.000123}, {"%E", F, 0, 1e100},
    {"%10.3e|", F, 0, 1.5}, {"%e", F, 0, 1e-310},
    {"%g", F, 0, 0.0001}, {"%g", F, 0, 0.00001}, {"%g", F, 0, 123456.0}, {"%g", F, 0, 1234567.0},
    {"%g", F, 0, 100.0}, {"%g", F, 0, 1.5}, {"%.3g", F, 0, 3.14159}, {"%.10g", F, 0, 0.1},
    {"%G", F, 0, 1e-10}, {"%g", F, 0, -0.0}, {"%10g|", F, 0, 2.5}, {"%.0g", F, 0, 25.0},
    {"%f", F, 0, INFINITY}, {"%5f|", F, 0, -INFINITY}, {"%f", F, 0, NAN}, {"%E", F, 0, INFINITY},
    {"%G", F, 0, NAN}, {"%08f|", F, 0, INFINITY},
    /* `#` (issue #28): the point stays, `%g` keeps its zeros. */
    {"%#g", F, 0, 1.0}, {"%#.0f", F, 0, 3.0}, {"%#e", F, 0, 2.0}, {"%#.0e", F, 0, 5.0},
    {"%#g", F, 0, 100000.0}, {"%#.3g", F, 0, 1.5}, {"%#.0g", F, 0, 25.0}, {"%#G", F, 0, 1e-10},
    {"%#x", I, 255}, {"%#X", I, 255}, {"%#x", I, 0}, {"%#o", I, 8}, {"%#o", I, 0},
    /* A byte from 0x80 up in a signed x86_64 `char` (0xE9 is -23 once
     * widened to int): `%c` prints the byte, `%hhu` the unsigned value. */
    {"%c", I, -23}, {"%d", I, -23}, {"%hhd", I, 233}, {"%hhu", I, -23}, {"%hhx", I, -23},
};

static void formats(void)
{
    char out[512];
    printf("pub const FORMATS: &[(&[u8], Arg, &[u8])] = &[\n");
    for (size_t k = 0; k < sizeof FORMATS / sizeof FORMATS[0]; k++) {
        const struct fcase *c = &FORMATS[k];
        int n;
        const char *f = c->fmt;
        /* The length modifier decides the C type the value is passed as. */
        if (c->kind == F)
            n = snprintf(out, sizeof out, f, c->f);
        else if (c->kind == S)
            n = snprintf(out, sizeof out, f, c->s);
        else if (strstr(f, "ld") || strstr(f, "lu") || strstr(f, "lx"))
            n = snprintf(out, sizeof out, f, (long)c->i);
        else if (strstr(f, "zu"))
            n = snprintf(out, sizeof out, f, (size_t)c->i);
        else
            n = snprintf(out, sizeof out, f, (int)c->i);
        printf("    (");
        rs_str(f);
        printf(", ");
        if (c->kind == F) {
            printf("Arg::Double(");
            rs_f64(c->f);
            printf(")");
        } else if (c->kind == S) {
            printf("Arg::Str(");
            rs_str(c->s);
            printf(")");
        } else {
            printf("Arg::Int(%lld)", c->i);
        }
        printf(", ");
        rs_bytes(out, (size_t)n);
        printf("),\n");
    }
    printf("];\n");
}

/* ---------------------------------------------------------------- numbers */

static void strtols(void)
{
    static const struct { const char *s; int base; } C[] = {
        {"42", 10}, {"  -17", 10}, {"+3", 10}, {"12abc", 10}, {"", 10}, {"abc", 10}, {"-", 10},
        {"0x1f", 16}, {"0x1f", 0}, {"0777", 0}, {"0x", 16}, {"z", 36}, {"9223372036854775807", 10},
        {"9223372036854775808", 10}, {"-9223372036854775809", 10}, {"99999999999999999999x", 10},
        {"\t\n 5", 10}, {"1e3", 10}, {" 0", 10}, {"-0", 10},
    };
    printf("/// (input, base, value, bytes read, errno)\n");
    printf("pub const STRTOL: &[(&[u8], i32, i64, usize, i32)] = &[\n");
    for (size_t k = 0; k < sizeof C / sizeof C[0]; k++) {
        char *end;
        errno = 0;
        long v = strtol(C[k].s, &end, C[k].base);
        int e = errno;
        printf("    (");
        rs_str(C[k].s);
        printf(", %d, %ld, %zu, %d),\n", C[k].base, v, (size_t)(end - C[k].s), e);
    }
    printf("];\n");
}

static void strtods(void)
{
    static const char *C[] = {
        "1.5", " -2e3x", "inf", "-Infinity", "nan", "1e400", "-1e400", "1e-400", ".5", "5.", "", "abc",
        "0x1p3", "1e", "1e+", "  +.e1", "3.14159265358979323846", "1_0", "0.1e-1z",
        /* Issue #28: hexadecimal subnormals (ERANGE only when inexact),
         * rounding to even, many digits, overflow; `nan(chars)`. */
        "0x1p-1074", "0x1p-1075", "0x1.8p-1074", "0x0.8p-1022", "0x1p-1080", "0x1p-1022",
        "0x1.0000000000001p-1022", "0x1.00000000000008p0", "0x1.000000000000081p0",
        "0x1.00000000000018p0", "0x123456789abcdef0123456789abcdefp-60",
        "0x1000000000000000000000000000000000001p-148", "0x1p1023", "0x1p1024", "-0x1.fp-1070",
        "0x.8p1", "0x", "0xg", "nan(123)", "nan(abc_9)x", "nan()", "nan(", "nan(a b)", "-nan(1)",
        /* A tie broken by a digit past 120 bits; a round-up that carries
         * into the next power of two; one that overflows. */
        "0x1.00000000000008000000000000000001p0", "0x1.00000000000008000000000000000000p0",
        "0x1.fffffffffffff8p0", "0x1.ffffffffffffffp1023", "0x0.0000000000001800000000000000001p-1022",
    };
    printf("/// (input, value, bytes read, errno)\n");
    printf("pub const STRTOD: &[(&[u8], f64, usize, i32)] = &[\n");
    for (size_t k = 0; k < sizeof C / sizeof C[0]; k++) {
        char *end;
        errno = 0;
        double v = strtod(C[k], &end);
        int e = errno;
        printf("    (");
        rs_str(C[k]);
        printf(", ");
        rs_f64(v);
        printf(", %zu, %d),\n", (size_t)(end - C[k]), e);
    }
    printf("];\n");
    static const char *A[] = {"42", " -7x", "abc", "+0", "  12 3", ""};
    printf("pub const ATOI: &[(&[u8], i32)] = &[\n");
    for (size_t k = 0; k < sizeof A / sizeof A[0]; k++) {
        printf("    (");
        rs_str(A[k]);
        printf(", %d),\n", atoi(A[k]));
    }
    printf("];\n");
}

/* ---------------------------------------------------------------- fgets */

/* One row of FGETS: the size and what fgets gave (NULL or the bytes). */
static void fgets_row(int size, const char *got)
{
    printf("    (%d, ", size);
    if (got == NULL) {
        printf("None");
    } else {
        printf("Some(");
        rs_str(got);
        printf(")");
    }
    printf("),\n");
}

/* The first fgets(buf, size, f) on a stream holding "ab\ncd\n": NULL or
 * the bytes it gave (issue #28: size 0 is NULL, size 1 an empty line).
 * Each size is a constant, as in fgets(buf, sizeof buf, f). Under
 * _FORTIFY_SOURCE a size the compiler cannot check against the buffer
 * goes to __fgets_chk instead, which gives NULL for size 1 (issue #35);
 * the runtime follows plain fgets. */
static void fgetss(void)
{
    static char text[] = "ab\ncd\n";
    char buf[16];
    FILE *f;
    printf("/// (size, what the first fgets gives on \"ab\\ncd\\n\")\n");
    printf("pub const FGETS: &[(usize, Option<&[u8]>)] = &[\n");
#define FGETS_ROW(size)                    \
    f = fmemopen(text, strlen(text), "r"); \
    memset(buf, 'z', sizeof buf);          \
    fgets_row(size, fgets(buf, size, f));  \
    fclose(f);
    FGETS_ROW(0)
    FGETS_ROW(1)
    FGETS_ROW(2)
    FGETS_ROW(3)
    FGETS_ROW(4)
    FGETS_ROW(10)
#undef FGETS_ROW
    printf("];\n");
}

/* ------------------------------------------------------------- buffering */

/* Calls on a file opened with fopen(path, "a"), with plain write()s of
 * 'E' through another descriptor appending to the same file (unbuffered,
 * as stderr is; what `> f 2>&1` shows of stdout and stderr). Each op's
 * letter is also the byte it writes: w fwrite, s fputs, c putc (n times),
 * f fprintf("%s%s", "", text) (vfprintf itself), g fprintf("%s", text)
 * (which the compiler turns into fputs), F fflush, E write(). Recorded:
 * the file size after each op and after fclose, and the file's bytes as
 * runs. Momus on PR #32: a buffer exactly full waits for the next byte;
 * fwrite and fputs write whole blocks at once. */
struct bop {
    char op;
    size_t n;
};
static const struct bop BUF_CASES[][6] = {
    {{'w', 5000}, {'w', 3192}, {'w', 4}},
    {{'w', 4096}, {'E', 2}, {'w', 1}},
    {{'w', 10}, {'w', 4086}, {'E', 3}, {'w', 1}},
    {{'w', 10}, {'w', 8182}, {'E', 1}, {'w', 1}},
    {{'c', 4096}, {'E', 3}, {'c', 1}},
    {{'f', 4096}, {'E', 3}, {'f', 1}},
    {{'f', 5000}, {'E', 1}, {'w', 1}},
    {{'f', 10}, {'f', 8182}, {'E', 1}, {'f', 1}},
    {{'s', 10}, {'s', 4086}, {'E', 2}, {'s', 1}},
    {{'s', 4096}, {'E', 2}},
    {{'g', 4096}, {'E', 2}, {'g', 1}},
    {{'g', 10}, {'g', 8182}, {'E', 1}, {'g', 1}},
    {{'w', 10}, {'F', 0}, {'w', 4096}, {'E', 1}, {'w', 1}},
    {{'c', 1}, {'w', 4095}, {'E', 1}},
};

static long file_size(const char *path)
{
    struct stat st;
    return stat(path, &st) == 0 ? (long)st.st_size : -1;
}

static void bufferings(void)
{
    static const char *path = "c_expected-buffer.tmp";
    static char text[9000];
    printf("/// (calls, the file size after each and after fclose, its bytes as runs)\n");
    printf("pub const BUFFERING: &[(&[(u8, usize)], &[u64], &[(u8, usize)])] = &[\n");
    for (size_t k = 0; k < sizeof BUF_CASES / sizeof BUF_CASES[0]; k++) {
        const struct bop *ops = BUF_CASES[k];
        FILE *fp = fopen(path, "w");
        fclose(fp);
        fp = fopen(path, "a");
        int fd = open(path, O_WRONLY | O_APPEND);
        long sizes[8];
        int ns = 0;
        printf("    (&[");
        for (int i = 0; ops[i].op; i++) {
            size_t n = ops[i].n;
            printf("%s(b'%c', %zu)", i ? ", " : "", ops[i].op, n);
            memset(text, ops[i].op, n);
            text[n] = '\0';
            switch (ops[i].op) {
            case 'w': fwrite(text, 1, n, fp); break;
            case 's': fputs(text, fp); break;
            case 'c': for (size_t j = 0; j < n; j++) putc('c', fp); break;
            case 'f': fprintf(fp, "%s%s", "", text); break;
            case 'g': fprintf(fp, "%s", text); break;
            case 'F': fflush(fp); break;
            case 'E': if (write(fd, text, n) != (ssize_t)n) abort(); break;
            }
            sizes[ns++] = file_size(path);
        }
        fclose(fp);
        close(fd);
        sizes[ns++] = file_size(path);
        printf("], &[");
        for (int i = 0; i < ns; i++)
            printf("%s%ld", i ? ", " : "", sizes[i]);
        printf("], &[");
        FILE *in = fopen(path, "rb");
        int prev = -1, first = 1;
        long run = 0;
        for (int ch; (ch = getc(in)) != EOF;) {
            if (ch == prev) {
                run++;
                continue;
            }
            if (prev >= 0) {
                printf("%s(b'%c', %ld)", first ? "" : ", ", prev, run);
                first = 0;
            }
            prev = ch;
            run = 1;
        }
        if (prev >= 0)
            printf("%s(b'%c', %ld)", first ? "" : ", ", prev, run);
        fclose(in);
        printf("]),\n");
    }
    remove(path);
    printf("];\n");
}

/* ---------------------------------------------------------------- errors */

static void errors(void)
{
    printf("pub const STRERROR: &[(i32, &[u8])] = &[\n");
    for (int e = 0; e <= 40; e++) {
        printf("    (%d, ", e);
        rs_str(strerror(e));
        printf("),\n");
    }
    printf("    (1000, ");
    rs_str(strerror(1000));
    printf("),\n];\n");
}

/* ---------------------------------------------------------------- ctype */

static void ctypes(void)
{
    /* One bit per class, in this order. */
    printf("/// Bits per byte (0..=255): alpha, digit, space, upper, lower, alnum,\n");
    printf("/// punct, print, cntrl, xdigit, blank, graph; then toupper, tolower.\n");
    printf("pub const CTYPE: &[(u16, u8, u8)] = &[\n");
    for (int c = 0; c < 256; c++) {
        unsigned bits = 0, b = 0;
        bits |= (isalpha(c) != 0) << b++;
        bits |= (isdigit(c) != 0) << b++;
        bits |= (isspace(c) != 0) << b++;
        bits |= (isupper(c) != 0) << b++;
        bits |= (islower(c) != 0) << b++;
        bits |= (isalnum(c) != 0) << b++;
        bits |= (ispunct(c) != 0) << b++;
        bits |= (isprint(c) != 0) << b++;
        bits |= (iscntrl(c) != 0) << b++;
        bits |= (isxdigit(c) != 0) << b++;
        bits |= (isblank(c) != 0) << b++;
        bits |= (isgraph(c) != 0) << b++;
        printf("    (%u, %d, %d),\n", bits, toupper(c), tolower(c));
    }
    printf("];\n");
}

int main(void)
{
    printf("// Generated by c_expected.c with glibc %s. Do not edit; build and run it again.\n\n",
           gnu_get_libc_version());
    formats();
    strtols();
    strtods();
    fgetss();
    bufferings();
    errors();
    ctypes();
    return 0;
}
