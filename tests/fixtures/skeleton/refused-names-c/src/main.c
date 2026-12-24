/* Names the checks of the crate refuse wherever they stand (issue #169). */
#include <stdio.h>

struct config {
    int include;
    int unsafe;
    int macro;
};

static int include(struct config *config, int unsafe)
{
    int macro = config->include + unsafe;
    config->unsafe += 1;
    return macro + config->macro;
}

int main(void)
{
    struct config config = {1, 2, 3};
    printf("%d %d\n", include(&config, 4), config.unsafe);
    return 0;
}
