---- MODULE RecOrderNext ----
EXTENDS Naturals, TLC
VARIABLES x, y
RECURSIVE R(_, _)
R(a, b) == IF <<a, b>> = <<0, 0>> THEN 0 ELSE IF <<a, b>> = <<9, 9>> THEN R(0, 0) ELSE 1
Init == x = 0 /\ y = 0 /\ TLCSet(1, 0)
Next == x = 0 /\ x' = 1 /\ y' = R(TLCGet(1) + x' - 1, IF TLCSet(1, 5) THEN 0 ELSE 1)
Inv == y = 0
====
