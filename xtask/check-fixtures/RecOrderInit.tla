---- MODULE RecOrderInit ----
EXTENDS Naturals, TLC
VARIABLES x, y
RECURSIVE R(_, _)
R(a, b) == IF <<a, b>> = <<0, 0>> THEN 0 ELSE IF <<a, b>> = <<9, 9>> THEN R(0, 0) ELSE 1
Init == x = 0 /\ TLCSet(1, 0) /\ y = R(TLCGet(1) + x, IF TLCSet(1, 5) THEN 0 ELSE 1)
Next == UNCHANGED <<x, y>>
Inv == y = 0
====
