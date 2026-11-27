#include <alloca.h>
static int check(int a,int b,int c,int d,int e,int f,int *p,int h) {
    *p=a+b+c+d+e+f+h;
    return *p;
}
struct pair {int a,b;};
static int *start = &(struct pair){4,8}.b;
int main(void) {
    int n=0;
    int *a = alloca(12);
    a[0]=42;
    int r = 7 + check(1,2,3,4,5,6,__builtin_alloca(sizeof(int)),8);
    int *p=&(struct pair){++n,3}.a;
    if (sizeof((int[]){++n, 2, 3})!=12) return 1;
    return r!=36 || a[0]!=42 || *start!=8 || *p!=1 || n!=1;
}
