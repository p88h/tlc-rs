---- MODULE LateRandomSuccessor ----
EXTENDS Naturals, TLC
CONSTANTS A, B
P == {A, B}
VARIABLES x, y
Init == x = [p \in P |-> 0] /\ y = 0
Next == \E p \in P : /\ x[p] < 2
                     /\ x' = [x EXCEPT ![p] = x[p] + 1]
                     /\ y' = RandomElement(0..3)
Spec == Init /\ [][Next]_<<x, y>>
Prop == \A p \in P : x[p] = 1 ~> x[p] = 2
Sym == Permutations(P)
====
