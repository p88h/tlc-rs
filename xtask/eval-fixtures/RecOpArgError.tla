---- MODULE RecOpArgError ----
EXTENDS Naturals
VARIABLE x
RECURSIVE Down(_)
Down(n) == IF n = 0 THEN 0 ELSE Down(n - 1)
Init == x = 0
Next == x' = (x + 1) % 4
Inv == Down(IF x = 3 THEN "a" ELSE x) = 0
====
