#!/bin/bash
set -euo pipefail
here=$(dirname "$0")
"$here/profile_run.sh" elevmed MultiCarElevator ElevatorSafetyMedium.cfg Elevator 30 20
"$here/profile_run.sh" kvsmed KeyValueStore MCKVSSafetyMedium.cfg MCKVS 30 20
"$here/profile_run.sh" dijk dijkstra-mutex/DijkstraMutex.toolbox/Safety-4-processors MC.cfg MC 25 20
"$here/profile_run.sh" elevlarge MultiCarElevator ElevatorSafetyLarge.cfg Elevator 40 20
echo ALLDONE
