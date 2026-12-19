---- MODULE InstanceOverrideBind ----
EXTENDS InstanceOverrideBindInner, TLC
VARIABLE x
Mine(s) == 42
I == INSTANCE InstanceOverrideBindInner WITH F <- Mine, y <- x
Init == x = 0 /\ y = 0
Next == /\ x' = (x + I!K + K) % 5
        /\ y' = (y + L(x)) % 3
Inv == /\ PrintT(<<"root", K, L(x), N>>)
       /\ PrintT(<<"inst", I!K, I!L(y), I!N>>)
       /\ I!K = 42
====
