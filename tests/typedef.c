typedef int value, *pointer;
typedef value triple[3];
typedef char byte;
typedef void nothing;

static value read_at(triple a, value i) { return a[i]; }
static nothing store(pointer p) { *p = 7; }

static int first(int a[]) { return a[0]; }

int main(nothing) {
    triple a;
    store(&a[2]);
    {
        typedef byte value;
        value n = 255;
        if (n != -1) return 1;
    }
    {
        int value = 4;
        if (value != 4) return 2;
    }
    a[0] = first(&a[2]);
    value n = read_at(a, 0);
    return n != 7;
}
