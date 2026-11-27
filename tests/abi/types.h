struct mixed { double f; int i; };
struct big { long a[3]; };
struct small { unsigned char a[3]; };
struct sse { float a, b; double c; };
struct mixed adjust(struct mixed p, long delta);
struct big grow(long x, struct big b, struct small s);
struct sse scale(struct sse a);
long pressure(long a,long b,long c,long d,long e,long f,struct mixed g,double h);

#pragma pack(push,1)
struct packed {char marker; double value;};
struct split {unsigned tag:7; unsigned long long value:64; unsigned end:1;};
#pragma pack(pop)
struct packed increment_packed(struct packed p);
struct split flip_split(struct split s);
struct extended { long double value; };
struct extended change_extended(int first, struct extended v, int last);
long var_records(int n,...);
