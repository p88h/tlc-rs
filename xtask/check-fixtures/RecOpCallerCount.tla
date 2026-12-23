---- MODULE RecOpCallerCount ----
EXTENDS Naturals, TLC
VARIABLES x, y
ASSUME TLCSet(1, 0)
RECURSIVE Fact(_)
Fact(k) == IF k = 0 THEN 1 ELSE k * Fact(k - 1)
Wrap(k) == IF k = 0 THEN 0 ELSE k + k + Fact(k)
Bump == TLCSet(1, TLCGet(1) + 1)
Init == x = 0 /\ y = 0
Next == /\ x' = (x + 1) % 2
        /\ y' = Wrap(IF Bump THEN x ELSE 0)'
Inv == TLCGet(1) < 4
====
