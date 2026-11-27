#ifndef OPERATIONS_H
#define OPERATIONS_H
#define PLUS(a,b) ((a) + (b))
#define TWICE(a) PLUS(a,a)
static int add_offset(int x) { return PLUS(x, OFFSET); }
#endif
