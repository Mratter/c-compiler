# A tour of the compiler

Start with [score.c](../tests/tour/score.c). It fits on one screen, has a real control-flow join, and depends on unsigned arithmetic. To reproduce the walk, run the commands below from the repository root. The default check also saves the preprocessed tokens, typed tree, SSA, native assembly, complete Wasm bytes and the results of calling the Wasm export. [Recorded walk](../results/tour.json) · [Capture script](../scripts/tour.py)

```powershell
cargo run --locked -- -E tests/tour/score.c
cargo run --locked -- --dump-ast tests/tour/score.c
cargo run --locked -- -O2 --dump-ssa tests/tour/score.c
cargo run --locked -- -O2 tests/tour/score.c
```

## Source to tokens

The driver chooses the target before it opens the translation unit. This matters as early as preprocessing. The predefined width of long can select a different declaration in a system header. Native builds read files through the filesystem. The browser registers header contents by virtual path before parsing input. Both paths reach the same preprocessor. [Driver](../src/main.rs) · [Target](../src/target.rs) · [Source files](../src/source_files.rs)

The lexer preserves boundaries between preprocessing tokens. Removing the comment in `int/**/x` must leave two identifiers. A function-like macro can introduce another macro invocation during rescanning. An active expansion must also stop its own name from expanding indefinitely. The preprocessor handles these rules on tokens. Replacing substrings before lexing would also rewrite names in strings and longer identifiers. In the example, the token `BONUS` becomes the parenthesized tokens `( 2u + 2u )`. The additions stay visible to the parser. [Lexer](../src/lexer.rs) · [Macro expansion](../src/macros.rs) · [Conditional inclusion](../src/condition.rs)

## Declarations, types and storage

The recursive-descent parser looks up typedefs in the active scope. The same spelling can start a declaration in one block and an expression in another. Declarators are collected outward from the identifier and applied in reverse, which distinguishes a pointer to a function from a function returning a pointer. A separate type-checking decision runs whenever the parser constructs a conversion, assignment, conditional or binary operation. This design gives both emitters the conversions C requires without making either emitter resolve typedefs. [Parser](../src/parser.rs) · [Declarators](../src/parser/declarator.rs) · [Typed expressions](../src/ast.rs)

In `score`, both the parameter and the result have type unsigned int. The suffix on `1u` makes the addition unsigned before the initializer assigns its result to `a`. The test `x & 1u` uses the low bit. The typed tree records the assignment in the taken arm and a return after the join. Automatic objects have distinct frame offsets at this stage. The optimizer can remove those memory locations once it proves the function accesses the objects only by value. [Integer conversions](../src/integer.rs) · [Example tree](../results/tour.json)

A record carries a layout definition shared by its uses. Its fields record byte offsets and, where necessary, bit ranges. An initializer walks member and array paths so two alternatives of a union remain distinguishable even at the same address. Static data keeps symbol relocations apart from scalar bits. Decimal and hexadecimal floating literals are rounded for the target format before emission. Rounding a long double first to the host's double would lose low bits that C code can observe. [Records](../src/record.rs) · [Initializers](../src/parser/initializer.rs) · [Constants](../src/constant.rs) · [Literal rounding](../src/real_literal.rs)

## Control flow and SSA

The control-flow builder works backward from a continuation. An if creates two successors, a loop gets a head and a backedge, and a switch maps case values to labels. The graph preserves gotos that enter the middle of nested statements. At -O2 the compiler attempts whole-function SSA for integer functions whose locals it can promote. A function with address-taking, an unknown call, floating-point operations or a volatile access can use the direct emitter. On x86, pure integer subexpressions within those functions can still use a smaller SSA region. [Control flow](../src/flow.rs) · [Whole-function lowering](../src/ssa.rs) · [Expression regions](../src/ir.rs)

Each assignment defines a value. Reading a local before the current block defines it creates a phi with an incoming value from each predecessor. The builder creates the phi before walking its predecessors so a loop can refer to its own head. In `score`, the entry defines `x`, the initializer defines `a = x + 1u`, and the taken arm defines another value for `a * 3u`. The return block's phi selects the incoming result. Substituting the multiplied value unconditionally would miscompile every even input. [SSA builder](../src/ssa.rs) · [Recorded phi and predecessor IDs](../results/tour.json)

Sparse conditional constant propagation tracks constants along executable edges. A merge keeps a constant only while every executable incoming edge agrees. Copy propagation removes redundant conversions and single-value phis. Value numbering reuses an expression when the earlier computation dominates the use. Dead-definition elimination starts at observable results and branch selectors. In the example, the two literal operands in `BONUS` become one immediate addend. The test on `x` still has two possible successors. [Data flow](../src/ssa/analysis.rs) · [Dominance and numbering](../src/ssa/numbering.rs)

## Registers, calls and bytes

The allocator accounts for phi operands on the incoming edge. It computes live sets to a fixed point, builds an interference graph and assigns physical registers or spill slots. A loop can keep a value live past the end of its defining block. Looking only at instruction order would miss that overlap. On an edge, a parallel copy can exchange two values. The native emitter saves the sources of a copy cycle before writing destinations. In `score`, the incoming values for `a` can share a physical register with the result of the phi. [Allocator](../src/ssa/allocation.rs) · [Native phi copies](../src/x86/ssa.rs) · [Loop regression](../tests/ssa_edges.c)

On x86-64 the example receives its unsigned argument through the first System V integer argument register and returns the result in eax. The emitted assembly masks the low bit, branches and adds the folded bonus. The system assembler and ELF linker produce the Linux executable. For less trivial calls the compiler itself decides how to divide records between integer registers, SSE registers and the stack. It emits the hidden result pointer or x87 return when the ABI requires one. The mixed-object tests run with GCC on either side of the call. [Native emitter](../src/x86.rs) · [System V calls](../src/x86/abi.rs) · [Mixed-object tests](../tests/abi)

The Wasm writer emits the type, import, function, table, memory, global, export, element, code and data sections. Each section has a length prefix, and many operands use signed or unsigned LEB128. Integer SSA values can live in Wasm locals. A dispatcher uses a program counter to represent arbitrary C control flow with structured Wasm instructions. This handles C gotos at the cost of extra dispatch instructions. The arithmetic example has no C library imports and runs directly in Node. The check calls it at both parities and at the largest unsigned input, where the first addition wraps. [Module writer](../src/wasm.rs) · [Binary encoding](../src/wasm/binary.rs) · [Optimized body](../src/wasm/function/ssa.rs) · [Executed inputs](../results/tour.json)

## Running software

For a program using stdio, the host connects the guest module to the pinned WASI libc module. They share memory and a table, which lets libc invoke a C function pointer and lets both modules interpret a pointer to the same bytes. The browser compiler itself is another Wasm module with its own memory. The worker transfers the C source to the compiler, validates the returned bytes with the browser engine, creates a fresh guest process and collects its output. The Lua and SQLite tabs instantiate binaries built from the pinned upstream sources. [Runtime packaging](../scripts/wasm_runtime.py) · [Guest linking](../web/runtime.mjs) · [Browser worker](../web/worker.mjs) · [Demo inputs](../scripts/build_web.py)

## Questions to test your explanation

1. What happens to a macro that expands to its own name? Follow rescanning and its disabled-name set. [macros.rs](../src/macros.rs)
2. How does `#if` skip a division by zero on the unused side of a logical expression? Follow the evaluation flag. [condition.rs](../src/condition.rs)
3. Where does a typedef stop being visible after a nested block? Trace the scope stack. [parser.rs](../src/parser.rs)
4. How do the parentheses in a function-pointer declarator change its type? Follow the derived operators. [declarator.rs](../src/parser/declarator.rs)
5. How do plain char and signed char stay distinct? Inspect integer identity and promotion. [integer.rs](../src/integer.rs)
6. When does long change width, and who makes the decision? Trace the active target through integer size. [target.rs](../src/target.rs) · [integer.rs](../src/integer.rs)
7. Which checks prevent dropping const through a nested pointer assignment? Follow pointer compatibility. [ast.rs](../src/ast.rs)
8. How does a packed bit-field span two storage words? Trace the byte fragments. [record.rs](../src/record.rs)
9. What happens when an initializer designates the same union twice? Inspect member selection and replacement. [initializer.rs](../src/parser/initializer.rs)
10. Where does a global function pointer acquire its link-time address? Trace the symbol in a static initializer. [constant.rs](../src/constant.rs) · [x86.rs](../src/x86.rs)
11. Why can a long double literal distinguish values that double cannot? Follow the requested precision into rounding. [real_literal.rs](../src/real_literal.rs) · [float.rs](../src/float.rs)
12. Which backedge supplies a loop phi? Find the definition returned by the predecessor lookup. [ssa.rs](../src/ssa.rs)
13. When can a constant branch discard one predecessor of a phi? Inspect executable edges. [analysis.rs](../src/ssa/analysis.rs)
14. Why can two equal-looking expressions in sibling branches need distinct definitions? Follow the dominator-tree traversal. [numbering.rs](../src/ssa/numbering.rs)
15. How does a value remain live between blocks that never mention it? Trace live-in and live-out sets. [allocation.rs](../src/ssa/allocation.rs)
16. What happens when two edge copies swap physical registers? Follow the cycle path. [Native SSA emitter](../src/x86/ssa.rs)
17. How do you test a record ABI when two identical mistakes in caller and callee could cancel out? Swap either side for a GCC object. [ABI runner](../scripts/programs.py) · [Inputs](../tests/abi)
18. How does a variadic function recover a record split between two register classes? Follow va_record and the overflow area. [abi.rs](../src/x86/abi.rs)
19. Where is a C goto resolved in a format with structured branches? Follow label resolution and Wasm dispatch. [flow.rs](../src/flow.rs) · [function.rs](../src/wasm/function.rs)
20. How does a nonlocal jump restore the right invocation during recursion? Inspect the saved frame, call site and Wasm exception tag. [jumps.rs](../src/wasm/function/jumps.rs)
21. How can guest code pass a callback to another Wasm instance? Follow the shared table and its reserved ranges. [wasm.rs](../src/wasm.rs) · [runtime.mjs](../web/runtime.mjs)
22. Which failures count against an outside-suite headline? Inspect directive handling and the verdict function. [torture.py](../scripts/torture.py) · [suites.py](../scripts/suites.py)
23. What distinguishes a miscompile from an oracle disagreement or timeout? Check the recorded runs before comparing checksums. [differential.py](../scripts/differential.py)
24. How can you tell whether a speedup changed the result? Inspect trial order, output comparison and gzip verification. [benchmarks.py](../scripts/benchmarks.py)
25. What would expose a playground that sent source to a server? Inspect the request log alongside the positive and negative browser cases. [browser.py](../scripts/browser.py)
