---- MODULE LivenessViewOrder ----
EXTENDS Integers
VARIABLES x, y
Init == x = 0 /\ y = 0
Next == \/ y = 0 /\ y' = 1 /\ x' = x
        \/ y = 0 /\ y' = 1 /\ x' = 1 - x
        \/ y = 1 /\ y' = 0 /\ x' = x
Spec == Init /\ [][Next]_<<x, y>>
Prop == <>(x = 1) \/ <>[][x' # x \/ y' # 1]_<<x, y>>
View == y
====
