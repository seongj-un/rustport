#ifndef NAMES_H
#define NAMES_H

typedef enum { LOW, MID, HIGH } level;
/* Two names for one unnamed enum; the first is behind a pointer. */
typedef enum { RED = 2, GREEN } *color_list, color, paint;
/* Not a type: constants only. */
enum { LEVELS_LEN = 3 };

extern const char *LEVELS[LEVELS_LEN];
extern const char *UNITS[];

level parse_level(const char *text);
color flip(color c);
void show_paint(paint p);
void set_unit(int i, const char *name);

#endif
