struct mixed { double f; int i; };
struct big { long a[3]; };
struct small { unsigned char a[3]; };
struct sse { float a, b; double c; };
struct mixed adjust(struct mixed p, long delta);
struct big grow(long x, struct big b, struct small s);
struct sse scale(struct sse a);
long pressure(long a,long b,long c,long d,long e,long f,struct mixed g,double h);
