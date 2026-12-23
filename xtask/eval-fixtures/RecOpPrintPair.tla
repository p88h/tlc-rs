---- MODULE RecOpPrintPair ----
EXTENDS Naturals, TLC
VARIABLE x
RECURSIVE Ping(_), Pong(_)
Ping(n) == IF n = 0 THEN Print(<<"ping", 0>>, 0) ELSE Pong(n - 1) + 1
Pong(n) == Print(<<"pong", n>>, Ping(n))
Init == x = 0
Next == x' = (x + 1) % 3
Inv == Ping(x + 1) >= 0
====
