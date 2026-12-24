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
 * __fprintf_chk instead of becoming fputs (the BUFFERING rows of 'g').
 * Another distribution's gcc needs -D_FORTIFY_SOURCE=3 for the same rows;
 * the program then runs on glibc 2.39. */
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

static void strtouls(void)
{
    static const struct { const char *s; int base; } C[] = {
        {"42", 10}, {" -1", 10}, {"18446744073709551615", 10}, {"18446744073709551616", 10},
        {"-18446744073709551616", 10}, {"-9223372036854775809", 10}, {"0xffg", 16}, {"0x1f", 0},
        {"0777", 0}, {"", 10}, {"-", 10}, {"x", 16}, {"zz", 36},
    };
    printf("/// (input, base, value, bytes read, errno)\n");
    printf("pub const STRTOUL: &[(&[u8], i32, u64, usize, i32)] = &[\n");
    for (size_t k = 0; k < sizeof C / sizeof C[0]; k++) {
        char *end;
        errno = 0;
        unsigned long v = strtoul(C[k].s, &end, C[k].base);
        int e = errno;
        printf("    (");
        rs_str(C[k].s);
        printf(", %d, %lu, %zu, %d),\n", C[k].base, v, (size_t)(end - C[k].s), e);
    }
    printf("];\n");
}

static void strtofs(void)
{
    /* 16777217 and 0.1's neighbours round once; 1.00000017881393432617187499
     * lies just under the middle of two floats, where a double is the
     * middle itself. */
    static const char *C[] = {
        "0.1", " \v-2.5e3x", "+7", "16777217", "1.00000017881393432617187499", "3.4028235e38", "3.4028236e38",
        "1e39", "-1e39", "1e-46", "1e-40", "0", "-0", "inf", "-NAN", "nan(12)", "0x1.8p1", "-0x10", "", "x", ".",
    };
    printf("/// (input, the float's bits, bytes read, errno)\n");
    printf("pub const STRTOF: &[(&[u8], u32, usize, i32)] = &[\n");
    for (size_t k = 0; k < sizeof C / sizeof C[0]; k++) {
        char *end;
        errno = 0;
        float v = strtof(C[k], &end);
        int e = errno;
        unsigned bits;
        memcpy(&bits, &v, sizeof bits);
        printf("    (");
        rs_str(C[k]);
        printf(", 0x%08x, %zu, %d),\n", bits, (size_t)(end - C[k]), e);
    }
    printf("];\n");
}

/* ---------------------------------------------------------------- scanf */

/* One fscanf on a file holding `in`: up to four variables, by kind: b h i l
 * are 1, 2, 4 and 8 byte integers, f a float, d a double, s a char[24].
 * Each starts as bytes 0x5a, so what C leaves alone shows. sscanf must
 * give the same (the inputs hold no NUL, or `file_only`). */
struct scase {
    const char *fmt, *kinds, *in;
    size_t n;
    int file_only;
};
#define SC(fmt, kinds, in) {fmt, kinds, in, sizeof in - 1, 0}
static const struct scase SCANFS[] = {
    /* white space, literals, the count, EOF against 0 */
    SC("%d", "i", "42"), SC("%d", "i", "  \n\t-17 x"), SC("%d", "i", ""), SC("%d", "i", "   "),
    SC("%d", "i", "abc"), SC("%d", "i", "-"), SC("%d", "i", "+x"), SC("%d %d", "ii", "5"),
    SC("%d%d", "ii", "1 -2"), SC("%d,%d", "ii", "1,2"), SC("%d,%d", "ii", "1 ,2"), SC("%d , %d", "ii", "1   ,2"),
    SC("%d,%d", "ii", "1,x"), SC("p%d=%d", "ii", "p10=20"), SC("p%d=%d", "ii", "p10:20"), SC("g%d", "i", "p1"),
    SC("abc", "", "abd"), SC("abc", "", "ab"), SC(" x", "", ""), SC("%d ", "i", "7  \n 8"), SC("%d\n", "i", "7"),
    SC("%d%%", "i", "50%!"), SC("%d%%", "i", "50 %"), SC("%d%%", "i", "50"), SC("%%%d", "i", " %3"),
    /* bases, prefixes, widths */
    SC("%i %i %i", "iii", "0x1f 017 9"), SC("%i", "i", "0xg"), SC("%i", "i", "08"), SC("%x", "i", "0xBEEF"),
    SC("%x", "i", "-1"), SC("%x%n", "ii", "0x"), SC("%X", "i", "fFg"), SC("%o", "i", "0789"), SC("%d", "i", "0x1F"),
    SC("%2d%2d", "ii", "12345"), SC("%2d", "i", "-5"), SC("%1d", "i", "-5"), SC("%3d", "i", "+123"),
    SC("%2x", "i", "0x1f"), SC("%3x", "i", "0x1f"), SC("%1i%d", "ii", "0x1"),
    /* lengths and overflow */
    SC("%d", "i", "2147483648"), SC("%d", "i", "-2147483649"), SC("%d", "i", "4294967296"),
    SC("%d", "i", "99999999999999999999"), SC("%d", "i", "-99999999999999999999"), SC("%u", "i", "-1"),
    SC("%u", "i", "4294967295"), SC("%u", "i", "99999999999999999999"), SC("%ld", "l", "9223372036854775807"),
    SC("%ld", "l", "9223372036854775808"), SC("%lu", "l", "18446744073709551615"), SC("%lu", "l", "-2"),
    SC("%lu", "l", "18446744073709551616"), SC("%lld", "l", "-5"), SC("%llu", "l", "7"), SC("%zu", "l", "123"),
    SC("%jd", "l", "-9"), SC("%td", "l", "-9"), SC("%lx", "l", "ffffffffffffffff"), SC("%hd", "h", "70000"),
    SC("%hu", "h", "-1"), SC("%hhd", "b", "300"), SC("%hhu", "b", "255"), SC("%hhx", "b", "1ff"),
    /* %c %s %[ */
    SC("%c", "b", " a"), SC(" %c", "b", " a"), SC("%c", "b", ""), SC("%3c", "s", "abcd"), SC("%5c", "s", "ab"),
    SC("%d%c", "ib", "7\n"), SC("%s", "s", "  word next"), SC("%s", "s", "  "), SC("%3s%s", "ss", "abcdef g"),
    SC("%*s %15s", "s", "skip keep"), SC("%*d", "", "5"), SC("%*d %d", "i", "5"), SC("%*d %d", "i", "5 6"),
    SC("%[a-c]", "s", "abcabcd"), SC("%[a-c]", "s", "xabc"), SC("%[a-c]", "s", ""), SC("%[^,],%s", "ss", "a b,c"),
    SC("%[^\n]", "s", "a line\nmore"), SC("%[^\n]", "s", "\nmore"), SC("%[]x]", "s", "x]]y"), SC("%[^]]", "s", "ab]c"),
    SC("%[-a]", "s", "a-b"), SC("%[a-]", "s", "a-b"), SC("%[c-a]", "s", "a-cb"), SC("%[0-9-]", "s", "1-2x"),
    SC("%2[0-9]:%2[0-9]", "ss", "12:345"), SC("%[ ]%d", "si", "  5"), SC("%*[^:]:%d", "i", "key:5"), SC("%[a", "s", "a"),
    SC("%31[^:]:%n", "si", "db:"), SC("%31[^:]:%n", "si", "db"), SC("%d %n", "ii", "12  x"), SC("%n%d", "ii", " 3"),
    SC("%d%hhn", "ib", "12"), SC("%d%*n%n", "ii", "12"),
    /* bytes from 0x80 up, and NUL in a file */
    SC("%s", "s", "\xc3\xa9 x"),
    SC("%[\x80-\xff]", "s", "\xc3\xa9x"), SC("%[^a]", "s", "\xff\xfe" "a"),
    {"%s", "s", "a\0b c", 5, 1}, {"%[^c]", "s", "a\0b c", 5, 1}, {"%d", "i", "1\0002", 3, 1},
    /* %f %lf */
    SC("%lf", "d", "3.25"), SC("%f", "f", "0.1"), SC("%lf", "d", "-.5e1x"), SC("%lf%c", "db", "1e x"),
    SC("%lf%c", "db", "1e+x"), SC("%lf", "d", "."), SC("%lf", "d", "-"), SC("%lf", "d", "x"), SC("%lf", "d", ""),
    SC("%lf%s", "ds", "1.2.3"), SC("%lf", "d", "0x1.8p1"), SC("%lf%s", "ds", "0xz"), SC("%lf", "d", "inf"),
    SC("%lf%s", "ds", "infix"), SC("%lf%s", "ds", "infant"), SC("%lf", "d", "INFINITY"), SC("%lf%s", "ds", "-nan 1"), SC("%lf", "d", "nap"),
    SC("%lf", "d", "1e999"), SC("%f", "f", "1e-50"), SC("%3lf%lf", "dd", "1.2345"), SC("%1f", "f", "-5"),
    SC("%2lf", "d", "05"), SC("%4lf%s", "ds", "infinity"), SC("%e %g %a", "fff", "1 2 3"), SC("%*f%d", "i", "1.5 2"),
    SC("%d%lf", "id", "1.5"), SC("%lf,%lf", "dd", "1,2"),
    /* a read past the end puts back the errno of the end */
    SC("%lf%d", "di", "1e999"), SC("%lf%d", "di", "1e999 "), SC("%d%d", "ii", "99999999999999999999"),
    /* what small programs do */
    SC("%*s %15s %31[^:]:%n", "ssi", "2024-01-02T03:04 ERROR db: gone"), SC("%*s %15s %31[^:]:%n", "ssi", "x INFO no-colon"),
    SC("%d-%d-%d", "iii", "2024-02-30"), SC("%d:%d:%d", "iii", "10:20"), SC("%s %d %f", "sif", "bob 42 1.5"),
    SC("(%d, %d)", "ii", "(3,4)"), SC("#%2x%2x%2x", "iii", "#ff8000"),
};

static void slots(unsigned char v[4][24], const char *kinds)
{
    printf("&[");
    for (int k = 0; kinds[k]; k++) {
        static const char names[] = "bhilfds";
        static const size_t sizes[] = {1, 2, 4, 8, 4, 8, 24};
        if (k)
            printf(", ");
        rs_bytes((char *)v[k], sizes[strchr(names, kinds[k]) - names]);
    }
    printf("]");
}

static void scanfs(void)
{
    printf("/// (format, kinds of the variables, input, returned, the variables' bytes,\n");
    printf("/// bytes of the file left unread, errno)\n");
    printf("pub const SCANF: &[(&[u8], &[u8], &[u8], i32, &[&[u8]], usize, i32)] = &[\n");
    for (size_t k = 0; k < sizeof SCANFS / sizeof SCANFS[0]; k++) {
        const struct scase *c = &SCANFS[k];
        unsigned char v[4][24], w[4][24];
        memset(v, 0x5a, sizeof v);
        memset(w, 0x5a, sizeof w);
        FILE *fp = tmpfile();
        fwrite(c->in, 1, c->n, fp);
        rewind(fp);
        errno = 0;
        int got = fscanf(fp, c->fmt, v[0], v[1], v[2], v[3]);
        int e = errno;
        size_t left = 0;
        while (getc(fp) != EOF)
            left++;
        fclose(fp);
        if (!c->file_only && (sscanf(c->in, c->fmt, w[0], w[1], w[2], w[3]) != got || memcmp(v, w, sizeof v) != 0)) {
            fprintf(stderr, "sscanf differs from fscanf: %s\n", c->fmt);
            exit(1);
        }
        printf("    (");
        rs_str(c->fmt);
        printf(", ");
        rs_str(c->kinds);
        printf(", ");
        rs_bytes(c->in, c->n);
        printf(", %d, ", got);
        slots(v, c->kinds);
        printf(", %zu, %d),\n", left, e);
    }
    printf("];\n");
}

/* -------------------------------------------------------------- getline */

/* Files as runs of one byte, a number of getc calls first (they move where
 * the 4096-byte blocks end), and the size `cap` starts with (0: line is
 * NULL): the length and cap after every getline, up to the -1. */
struct run {
    char byte;
    size_t n;
};
struct gcase {
    size_t skip, cap;
    struct run runs[8];
};
static const struct gcase GETLINES[] = {
    {0, 0, {{0, 0}}},
    {0, 0, {{'a', 3}, {'\n', 2}, {'b', 2}}},
    {0, 0, {{'a', 118}, {'\n', 1}, {'b', 119}, {'\n', 1}, {'c', 238}, {'\n', 1}, {'d', 1000}, {'\n', 1}}},
    {0, 32, {{'a', 31}, {'\n', 1}, {'b', 200}, {'\n', 1}, {'c', 1}}},
    {0, 0, {{'a', 4095}, {'\n', 1}, {'b', 4096}, {'\n', 1}, {'c', 9000}, {'\n', 1}, {'d', 5}}},
    {0, 0, {{'a', 10000}}},
    {4000, 0, {{'a', 4100}, {'\n', 1}, {'b', 90}, {'\n', 1}}},
    {1, 0, {{'\n', 1}}},
    {0, 0, {{'\0', 3}, {'x', 1}, {'\n', 1}, {'\0', 1}}},
};

static void getlines(void)
{
    printf("/// (getc calls before, cap at first, the file as runs, (returned, cap) per getline)\n");
    printf("pub const GETLINE: &[(usize, usize, &[(u8, usize)], &[(isize, usize)])] = &[\n");
    for (size_t k = 0; k < sizeof GETLINES / sizeof GETLINES[0]; k++) {
        const struct gcase *c = &GETLINES[k];
        FILE *fp = tmpfile();
        printf("    (%zu, %zu, &[", c->skip, c->cap);
        for (int i = 0; i < 8 && c->runs[i].n; i++) {
            printf("%s(%d, %zu)", i ? ", " : "", c->runs[i].byte, c->runs[i].n);
            for (size_t j = 0; j < c->runs[i].n; j++)
                putc(c->runs[i].byte, fp);
        }
        rewind(fp);
        for (size_t j = 0; j < c->skip; j++)
            getc(fp);
        size_t cap = c->cap;
        char *line = cap ? malloc(cap) : NULL;
        ssize_t n;
        printf("], &[");
        do {
            n = getline(&line, &cap, fp);
            printf("(%zd, %zu)%s", n, cap, n < 0 ? "" : ", ");
        } while (n >= 0);
        printf("]),\n");
        free(line);
        fclose(fp);
    }
    printf("];\n");
}

/* Reads of one file by turns: each takes up where the last one stopped. */
static void reads_by_turns(void)
{
    static const char text[] = "12 apples\n7\nline two\nx=3;y=4\nlast";
    FILE *fp = tmpfile();
    char buf[32], *line = NULL;
    size_t cap = 0;
    int a = 0, b = 0, got;
    fputs(text, fp);
    rewind(fp);
    printf("pub const BY_TURNS_TEXT: &[u8] = ");
    rs_str(text);
    printf(";\n/// fscanf \"%%d\", getc, getline, fscanf \"%%d\", fgets(5), getline, fscanf \"x=%%d;y=%%d\",\n");
    printf("/// getline, getline, feof, getline, fscanf \"%%d\": what each gave.\n");
    printf("pub const BY_TURNS: &[&[u8]] = &[");
#define TURN(...) do { char t[64]; int n = snprintf(t, sizeof t, __VA_ARGS__); rs_bytes(t, (size_t)n); printf(", "); } while (0)
    got = fscanf(fp, "%d", &a);
    TURN("%d %d", got, a);
    got = getc(fp);
    TURN("%d", got);
    got = (int)getline(&line, &cap, fp);
    TURN("%d %s", got, line);
    got = fscanf(fp, "%d", &a);
    TURN("%d %d", got, a);
    TURN("%s", fgets(buf, 5, fp));
    got = (int)getline(&line, &cap, fp);
    TURN("%d %s", got, line);
    got = fscanf(fp, "x=%d;y=%d", &a, &b);
    TURN("%d %d %d", got, a, b);
    got = (int)getline(&line, &cap, fp);
    TURN("%d %s", got, line);
    got = (int)getline(&line, &cap, fp);
    TURN("%d %s", got, line);
    TURN("%d", feof(fp) != 0);
    got = (int)getline(&line, &cap, fp);
    TURN("%d", got);
    got = fscanf(fp, "%d", &a);
    TURN("%d", got);
#undef TURN
    printf("];\n");
    free(line);
    fclose(fp);
}

/* ----------------------------------------------------------------- rand */

static void rands(void)
{
    static const unsigned seeds[] = {1, 0, 42, 7, 123456789, 2147483647u, 2147483648u, 4294967295u};
    printf("/// What rand() gives first without srand.\n");
    printf("pub const RAND_UNSEEDED: [i32; 3] = [%d", rand());
    printf(", %d", rand());
    printf(", %d];\n", rand());
    printf("/// (seed, the first five numbers, the 1000th)\n");
    printf("pub const RAND: &[(u32, [i32; 5], i32)] = &[\n");
    for (size_t k = 0; k < sizeof seeds / sizeof seeds[0]; k++) {
        srand(seeds[k]);
        printf("    (%u, [", seeds[k]);
        for (int i = 0; i < 5; i++)
            printf("%s%d", i ? ", " : "", rand());
        int last = 0;
        for (int i = 5; i < 1000; i++)
            last = rand();
        printf("], %d),\n", last);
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
    strtouls();
    strtofs();
    scanfs();
    getlines();
    reads_by_turns();
    rands();
    fgetss();
    bufferings();
    errors();
    ctypes();
    return 0;
}
