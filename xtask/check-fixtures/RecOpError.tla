---- MODULE RecOpError ----
EXTENDS Naturals
VARIABLE x
RECURSIVE Sum(_, _)
Sum(s, i) == IF i = 0 THEN s ELSE s + Sum(s, i - 1)
RECURSIVE Bad(_)
Bad(n) == IF n = 0 THEN {} + 1 ELSE 1 + Bad(n - 1)
Init == x = 0
Next == x' = (x + 1) % 4
Inv == Sum(x, 3) >= 0 /\ (x = 2 => Bad(Sum(x, 1) - 4) > 0)
====
