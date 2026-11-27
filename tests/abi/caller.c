#include "types.h"
int main(void) {
    struct mixed m = {1.25,7};
    struct mixed n = adjust(m,3);
    if (n.f!=1.75 || n.i!=10 || m.i!=7) return 1;
    struct small s = {{5,6,7}};
    struct big b = {{10,20,30}};
    b = grow(3,b,s);
    if (b.a[0]!=18 || b.a[1]!=26 || b.a[2]!=37) return 2;
    struct sse v = {0.25f,1.5f,1.75};
    v = scale(v);
    if (v.a!=0.5f || v.b!=6.f || v.c!=14.) return 3;
    struct packed p = {67,2.5};
    p = increment_packed(p);
    if (sizeof(p)!=9 || p.marker!=67 || p.value!=4.5) return 4;
    struct split t = {93,0x8000000000000200ULL,1};
    t = flip_split(t);
    if(sizeof(t)!=9 || t.tag!=93 || t.value!=0x8000000000000221ULL || t.end!=1) return 5;
    struct extended q = {3.5L};
    q = change_extended(7,q,2);
    if(q.value!=8.5L || var_records(3,n,q,b)!=56) return 6;
    return pressure(1,2,3,4,5,6,n,2.25) != 35;
}
