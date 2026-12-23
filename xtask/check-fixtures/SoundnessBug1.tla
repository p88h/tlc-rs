---- MODULE SoundnessBug1 ----
EXTENDS Naturals
VARIABLES x, y
RECURSIVE Zero(_)
Zero(n) == IF n = 0 THEN 0 ELSE Zero(n - 1)
PrimeArg(z) == z'
HO(F(_)) == LET Inner(v) == F(v) + Zero(1) IN Inner(x)
Init == x = 0 /\ y = 0
Next == x = 0 /\ x' = 1 /\ y' = HO(PrimeArg)
Inv == y = 0
====
