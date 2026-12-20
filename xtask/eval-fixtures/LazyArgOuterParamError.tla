---- MODULE LazyArgOuterParamError ----
EXTENDS Integers, TLC
VARIABLE x
Chk(p) == LET F(a) == <<p, a>> IN F(10 \div x)[2] > 0
Init == x = 0
Next == x' = x
Inv == Chk(Assert(x # 0, "boom"))
====
