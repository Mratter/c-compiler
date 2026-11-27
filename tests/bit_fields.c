struct Flags { char head; unsigned on:1, level:4; signed delta:6; unsigned :0; short tail; };
static struct Flags initial = {12,1,9,-17,763};
int main(void) {
    struct Flags f = initial;
    if(sizeof(f)!=8 || f.head!=12 || f.delta!=-17 || f.level!=9 || f.tail!=763) return 1;
    if ((f.delta = 63)!=-1 || f.on!=1 || (f.level+=10)!=3) return 2;
    if (f.delta++!=-1 || f.delta || -1>=f.on) return 3;
    struct Flags pair[2] = {{0,0,1,2,3},{0,1,2,-2,4}};
    struct Flags *p=pair;
    p++->level *= 3;
    return pair[0].level!=3 || pair[1].level!=2 || p!=pair+1;
}
