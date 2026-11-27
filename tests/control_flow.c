int main(void) {
    int a[] = {1,2,4}, *p=a, sum=0;
    *p++ += 5;
    if (p-a!=1 || a[0]!=6 || (1 ? 7 : *p++)!=7 || p!=a+1) return 1;
    for (int i=0; i<7; i++) {
        switch(i) {
        case 1: case 3: continue;
        case 5: goto done;
        default: sum += i;
        }
        if (i==2) { do {sum++; break;} while(1); }
    }
    return 2;
done:
    if (sum!=7) return 3;
    int j=0;
    do { j++; continue; } while(j<3);
    return (j += 4, j!=sum);
}
