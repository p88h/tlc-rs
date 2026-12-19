---- MODULE LivenessSymmetryOrder ----
EXTENDS Integers, TLC
CONSTANTS a, b
S == {a, b}
Other(n) == CHOOSE z \in S \ {n} : TRUE
VARIABLES x, y
Init == x \in S /\ y = 0
N ==  \/ y = 0 /\ y' = 1 /\ x' = x
      \/ y = 0 /\ y' = 2 /\ x' = x
      \/ y = 1 /\ y' = 2 /\ x' = x
      \/ y = 1 /\ y' = 2 /\ x' = Other(x)
      \/ y = 2 /\ y' = 1 /\ x' = x
Spec == Init /\ [][N]_<<x, y>> /\ WF_<<x, y>>(N)
Prop == <>[][x' = x]_<<x, y>>
Sym == Permutations(S)
====
