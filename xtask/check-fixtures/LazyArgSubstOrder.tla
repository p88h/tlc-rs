---- MODULE LazyArgSubstOrder ----
EXTENDS Naturals, TLC
VARIABLE x
I == INSTANCE LazyArgSubV WITH z <- PrintT(<<"z", x>>)
Init == x = 0
Next == x = 0 /\ x' = IF I!G(PrintT("arg"))[2] THEN 1 ELSE 2
Inv == TRUE
====
