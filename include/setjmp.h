#ifndef _COMPILER_SETJMP_H
#define _COMPILER_SETJMP_H
typedef unsigned int jmp_buf[5];
int setjmp(jmp_buf);
void longjmp(jmp_buf,int);
#endif
