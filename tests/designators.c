struct pair {int a,b;};
struct block {struct pair v[2]; int tail;};
static struct block nested[] = {[2].v[0].b=7, 11, 13, 17, [0]={1,2,{3,4},5}, [2].v[0].a=3};
union u {int number; struct pair p;};
static union u which = {.p={3,4},.number=9};
struct flags { unsigned a:3, b:4;};
static struct flags f = {.a=2,.b=7,.a=5};
int main(void) {
    struct block value = {.v[1].b=9,.v[0]={3,4},.v[1]={2}};
    return sizeof(nested)!=3*sizeof(struct block) || nested[2].v[0].b!=7
        || nested[2].v[1].a!=11 || nested[2].v[1].b!=13 || nested[2].tail!=17
        || nested[0].v[1].b!=4 || nested[2].v[0].a!=3 || nested[1].tail
        || which.number!=9 || f.a!=5 || f.b!=7 || value.v[1].b || value.v[0].b!=4;
}
