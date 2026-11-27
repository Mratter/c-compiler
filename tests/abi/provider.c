#include "types.h"
struct mixed adjust(struct mixed p, long delta) {
    p.f += 0.5;
    p.i += delta;
    return p;
}
struct big grow(long x, struct big b, struct small s) {
    b.a[0] += s.a[0]+x;
    b.a[1] += s.a[1];
    b.a[2] += s.a[2];
    return b;
}
struct sse scale(struct sse a) {
    a.a *= 2; a.b *= 4; a.c *= 8;
    return a;
}
long pressure(long a,long b,long c,long d,long e,long f,struct mixed g,double h) {
    return a+b+c+d+e+f+g.i+(long)(g.f+h);
}

struct packed increment_packed(struct packed p) { p.value+=2; return p; }
struct split flip_split(struct split s) { s.value^=0x21ULL; return s; }
