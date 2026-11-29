// Golden trace vectors for hunt, attack area and idle mood target searches under
// attack priority sets: the trace of gen_s14_hunt_states.cpp with three sets made
// by the reference script engine, a distance modifier per scene, and each unit
// given none, the default set or one of the three, changed during the trace.
//
//   python3 scripts/build_oracle.py tests/cpp_harness/gen_s14_priority.cpp -o /tmp/gen
//   /tmp/gen docs/golden_vectors/S14_Priority.json
//
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface10doPathfindEP25PathfindServicesInterface
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIPathfind.cpp.o __ZN10Pathfinder19getMoveAwayFromPathEP6ObjectS1_P4PathS1_S3_
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a PartitionManager.cpp.o __ZN16PartitionManager26getGroundOrStructureHeightEff
// oracle-wrap: GeneralsMD/Code/GameEngine/libz_gameengine.a AIUpdate.cpp.o __ZN17AIUpdateInterface17getNextMoodTargetEbb
//
// Not covered: changing a set's priorities during the trace (the script actions'
// effect on the sets is in gen_script_orders.cpp), containers, loading a save.
// Not shown: the priority set of an idle mood search. Idle searches are the
// reference's own here, but passing no set in the port still matches every row.
#define S14_HUNT 1
#define S14_PRIORITY 1
#include "gen_s14_attack_states.cpp"
