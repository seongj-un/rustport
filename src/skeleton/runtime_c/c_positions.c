/* Makes the calls of a script on one file and prints what each gives: the
 * other side of the test `positions_match_the_c_library` (tests.rs), which
 * builds it with cc and makes the same calls on the C runtime.
 *
 *     c_positions FILE SCRIPT
 *
 * A script line is a letter and up to two numbers. `o` ends the last case:
 * it writes a new FILE of so many bytes and opens it with the mode at its
 * end (`o 40 0 r`). An answer is the letter, the value returned, a hash of
 * the bytes read (or the number scanned) and errno. */
#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

/* Lines of 37 bytes with short numbers, and bytes a char sees as EOF. */
static int byte_at(long i)
{
    if (i % 37 == 36)
        return '\n';
    if (i % 41 == 40)
        return 0xff;
    return i % 5 == 4 ? ' ' : (int)('0' + i % 10);
}

static unsigned hash(const char *s, size_t n)
{
    unsigned h = 2166136261u;
    for (size_t i = 0; i < n; i++)
        h = (h ^ (unsigned char)s[i]) * 16777619u;
    return h;
}

/* Closes the file and prints its size and a hash of what it holds. */
static void end(FILE *f, const char *path)
{
    int closed = fclose(f);
    struct stat st;
    if (stat(path, &st) != 0)
        exit(3);
    char *all = malloc((size_t)st.st_size + 1);
    f = fopen(path, "rb");
    size_t n = fread(all, 1, (size_t)st.st_size, f);
    fclose(f);
    printf("end %d %zu %u\n", closed, n, hash(all, n));
    free(all);
}

int main(int argc, char **argv)
{
    static char buf[20000];
    char row[100], *line = NULL;
    size_t cap = 0;
    FILE *f = NULL, *script = argc == 3 ? fopen(argv[2], "r") : NULL;
    if (!script)
        return 2;
    while (fgets(row, sizeof row, script)) {
        char mode[4] = "";
        long a = 0, b = 0, got = 0;
        unsigned seen = 0;
        int number = 0;
        struct stat st;
        sscanf(row + 1, "%ld %ld %3s", &a, &b, mode);
        if (row[0] == 'o') {
            if (f)
                end(f, argv[1]);
            f = fopen(argv[1], "wb");
            for (long i = 0; i < a; i++)
                putc(byte_at(i), f);
            fclose(f);
            f = fopen(argv[1], mode);
            continue;
        }
        errno = 0;
        switch (row[0]) {
        case 'g': got = getc(f); break;
        case 'l':
            got = fgets(buf, (int)a, f) ? (long)strlen(buf) : -1;
            seen = got > 0 ? hash(buf, (size_t)got) : 0;
            break;
        case 'r':
            got = (long)fread(buf, 1, (size_t)a, f);
            seen = hash(buf, (size_t)got);
            break;
        case 'n':
            got = getline(&line, &cap, f);
            seen = got > 0 ? hash(line, (size_t)got) : 0;
            break;
        case 'i':
            got = fscanf(f, "%d", &number);
            seen = (unsigned)number;
            break;
        case 's': got = fseek(f, a, (int)b); break;
        case 't': got = ftell(f); break;
        case 'w': rewind(f); break;
        case 'u': got = ungetc((int)a, f); break;
        case 'e': got = (feof(f) != 0) + 2 * (ferror(f) != 0); break;
        case 'c':
            for (long i = 0; i < a; i++)
                got = fputc((int)b, f);
            break;
        case 'b':
            memset(buf, (int)b, (size_t)a);
            got = (long)fwrite(buf, 1, (size_t)a, f);
            break;
        case 'f': got = fflush(f); break;
        case 'z': got = stat(argv[1], &st) == 0 ? (long)st.st_size : -1; break;
        default: return 4;
        }
        int e = errno;
        printf("%c %ld %u %d\n", row[0], got, seen, e);
    }
    if (f)
        end(f, argv[1]);
    free(line);
    return 0;
}
