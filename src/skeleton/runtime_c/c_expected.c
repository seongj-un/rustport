/* Writes expected.rs: what glibc prints and returns for the inputs the C
 * runtime is tested on (src/skeleton/runtime_c/tests.rs).
 *
 *     cc -std=c11 -O0 -o /tmp/c_expected src/skeleton/runtime_c/c_expected.c -lm
 *     /tmp/c_expected > src/skeleton/runtime_c/expected.rs
 *
 * Build it with the server's gcc and glibc and commit the result; the
 * tests then hold glibc's real output, fixed. It is not part of the
 * runtime that converted crates get. */
#define _GNU_SOURCE
#include <ctype.h>
#include <errno.h>
#include <gnu/libc-version.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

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
    errors();
    ctypes();
    return 0;
}
