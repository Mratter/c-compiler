#define JOIN(a,b) a ## b
#define NAME(n) JOIN(value_,n)
#define SPELL(x) #x
#define ARGS(a,...) sum(a,__VA_ARGS__)
#define SUM3(x,y,z) ((x)+(y)+(z))

static int value_12 = 17;
static int sum(int x, int y, int z) { return SUM3(x,y,z); }

int main(void) {
    char *spaced = SPELL(a+b /* comment */ + "x");
    if (spaced[1] != '+' || spaced[3] != ' ' || spaced[6] != '"') return 1;
    if (NAME(12) != 17 || JOIN(,value_12) != 17 || JOIN(value_12,) != 17) return 2;
    return ARGS(1,2,3) != 6;
}
