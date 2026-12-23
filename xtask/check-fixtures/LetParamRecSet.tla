---- MODULE LetParamRecSet ----
EXTENDS Naturals, TLC
VARIABLE x
RECURSIVE R(_)
R(n) == IF n = 0 THEN 0 ELSE R(n - 1)
Outer(p) == LET In(a) == <<p, a>> = <<TRUE, 7>> /\ R(1) = 0 IN In(TLCGet(1))
Init == x = 0 /\ TLCSet(1, 0)
Next == x < 1 /\ IF Outer(TLCSet(1, 7)) THEN x' = x + 1 ELSE x' = x + 2
Inv == x # 2
====
