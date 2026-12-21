---- MODULE LazyArgSubstUnread ----
EXTENDS Naturals, TLC
VARIABLE x
I == INSTANCE LazyArgSubZ WITH z <- (IF TLCSet(1, 1) THEN x ELSE x)
Init == x = 0 /\ TLCSet(1, 0)
Next == x' = x
Inv == I!G = 2 /\ TLCGet(1) = 1
====
