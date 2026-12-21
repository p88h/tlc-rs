---- MODULE LetParamRecPass ----
EXTENDS Naturals, TLC
VARIABLES x
RECURSIVE Rc(_)
Rc(n) == IF n = 0 THEN 0 ELSE Rc(n - 1)
Outer(p) == LET Q(a) == <<p, a, Rc(a)>> IN Q(IF TLCSet(1, 5) THEN 0 ELSE 1)
Init == x = 0 /\ TLCSet(1, 0)
Next == x < 1 /\ x' = Outer(TLCGet(1))[1] + 1
Inv == x = 0 \/ x = 6
====
