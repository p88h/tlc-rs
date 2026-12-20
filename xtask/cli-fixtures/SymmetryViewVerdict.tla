---- MODULE SymmetryViewVerdict ----
EXTENDS Naturals, TLC
CONSTANTS s1, s2
VARIABLES x, p, h
vars == <<x, p, h>>
S == {s1, s2}
Init == x \in 0..2 /\ p \in S /\ h = 0
A0 == (p # s2 \/ p = s1) /\ x' = (x + h) % 3 /\ p' = p /\ h' \in {0,1}
A1 == TRUE /\ x' = (x + 1) % 3 /\ p' = p /\ h' \in {0,1}
A2 == TRUE /\ x' \in 0..2 /\ p' = p /\ h' = 1
Next == A0 \/ A1 \/ A2
Spec == Init /\ [][Next]_vars /\ SF_vars(A2) /\ WF_vars(Next)
Perms == Permutations(S)
V1 == <<x, p>>
V2 == <<p, h>>
Prop0 == []<><<A0>>_vars
====
