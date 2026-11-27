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
    return pressure(1,2,3,4,5,6,n,2.25) != 35;
}
