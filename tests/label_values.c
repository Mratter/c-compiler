/* GNU label values and computed goto, including a static dispatch table. */
void abort(void);

static int run(const unsigned char *program) {
    static void *table[] = {&&add, &&sub, &&stop};
    int acc = 0;
    goto *table[*program++];
add:
    acc += 3;
    goto *table[*program++];
sub:
    acc -= 1;
    goto *table[*program++];
stop:
    return acc;
}

int main(void) {
    static const unsigned char program[] = {0, 0, 1, 0, 2};
    if (run(program) != 8) abort();
    void *where = &&done;
    int n = 0;
again:
    if (++n < 3) goto again;
    goto *where;
    abort();
done:
    return n == 3 ? 0 : 1;
}
