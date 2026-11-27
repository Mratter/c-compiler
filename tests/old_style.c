int old(x, f, c)
unsigned char c;
float f;
long x;
{
    return c + (int)(2*f) + (int)x;
}

int main(void) { return old(10L,2.5,257) != 16; }
