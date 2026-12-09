#include <stdio.h>
#include <string.h>

/* Pointer parameters the body compares with NULL may be absent, so the
 * rules cannot write them as references (issue #35). */

int len_or_zero(const char *s)
{
    return s == NULL ? 0 : (int)strlen(s);
}

int starts(const char *s)
{
    return 0 != s && s[0] != '\0';
}

int blank(const char *s)
{
    return !s || !*s;
}

void show(const char *label)
{
    if (label)
        printf("%s\n", label);
}

void put(int *out, int v)
{
    if (out != (void *)0)
        *out = v;
}

int plain(const char *s)
{
    return (int)strlen(s);
}

int walk(const char *s)
{
    int n = 0;
    while (s && *s) {
        s++;
        n++;
    }
    return n;
}

const char *pick(const char *a, const char *b)
{
    return a ? a : b;
}

int main(void)
{
    int n = 0;
    put(&n, len_or_zero("abc") + starts(NULL) + blank("") + plain("xy") + walk(pick(NULL, "q")));
    show(NULL);
    show("done");
    printf("%d\n", n);
    return 0;
}
