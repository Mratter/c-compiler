/* A bit-field that int can represent promotes to int, also as the right operand
   of a comma. Found by differential fuzzing (Csmith seed 102140 rebuilt with
   ILP32 constant types): the comparison below was done in unsigned arithmetic. */
void abort(void);

union narrow { unsigned f : 30; };
static unsigned char other = 0x7b;

static int test(union narrow u) {
    if ((-6) > (other, u.f)) return 1;
    if (-1 >= u.f) return 2;
    if ((other, u.f) - 0x40000000 >= 0) return 3;
    return 0;
}

int main(void) {
    union narrow u = {4294967286u};
    if (u.f != 0x3ffffff6 || test(u)) abort();
    return 0;
}
