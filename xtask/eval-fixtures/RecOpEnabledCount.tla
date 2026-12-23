---- MODULE RecOpEnabledCount ----
EXTENDS Naturals, TLC
VARIABLE x
ASSUME TLCSet(1, 0)
RECURSIVE Sum(_)
Sum(n) == IF n = 0 THEN 0 ELSE n + Sum(n - 1)
Bump == TLCSet(1, TLCGet(1) + 1)
Init == x = 0
Next == x' = x
Inv == /\ ENABLED (x' = Sum(IF Bump THEN x + 2 ELSE 0))
       /\ TLCGet(1) < 3
====
