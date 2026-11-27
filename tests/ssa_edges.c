/* Two live values exchange places on a loop edge. The other path carries a
   constant through a join and the switch has a shared destination. */
int rotate(int rounds, int x, int y) {
    int total = 0;
    while (rounds-- > 0) {
        int t = x;
        x = y;
        y = t;
        switch (rounds & 3) {
        case 0: case 1: total += x; break;
        default: total -= y;
        }
    }
    return 100 * x + 10 * y + total;
}
int main(void) {
    return rotate(0,2,5)!=250 || rotate(1,2,5)!=525 ||
           rotate(2,2,5)!=257 || rotate(3,2,5)!=525;
}
