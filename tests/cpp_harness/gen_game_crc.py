#!/usr/bin/env python3
"""Records the reference engine's `GameLogic::getCRC`, section by section, at the
frames where it computes one itself, up to `LAST_FRAME` (`env:local-full`).

The games, the stock headless engine and the commands are those of
`gen_game_start.py`. Under lldb the engine stops where it enters `getCRC` with
`CRC_RECALC`, and `gen_game_crc.cpp` hashes the world with the engine's own `crc`
functions; the deep total must equal what the engine's `getCRC` returns for the same
state, or the run fails.

The dumps (every transfer's bytes, and template names) go to the scratch directory
and are never committed. `docs/golden_vectors/GameCrc.json` holds one line per game
and frame, digests only:

    <game> <frame> <5 deep> <5 plain> <ids> <list> <6 digests>

Each five are the running CRC after the objects, the seed, the partition, the player
list and the AI; the last is the total. The deep five are what this build's `getCRC`
computes (it is built with `DEEP_CRC_TO_MEMORY`: `XferDeepCRC`, which puts a length
before every ascii string); the plain five are the same through `XferCRC`. `ids`
are the object ids in list order, as runs; `list` is four hex digits per object, in
that order, digesting what the object itself transferred (deep). The six digests are of
what the seed, partition and player list sections transferred, and the AI section's
pathfinder, AI data and groups (deep).

`--long` plays every game to its replay's end instead and writes
`docs/golden_vectors/GameCrcLong.json`, one smaller line per game and checkpoint:

    <game> <frame> <5 deep> <5 plain> <objects> <ids digest> <objects digest> <6 digests>

`objects` counts the objects; `ids digest` digests their ids in list order and
`objects digest` every object's own transfers in that order. To compare object by
object, rerun one replay with `--long <replay.rep>` and read the dumps left in the
scratch directory. The comparison is `golden_game_crc_long.rs`.

The rows are read out of the running stock engine, not an oracle build over the
library, so there is no `-O0` or sanitizer build to compare.

usage: gen_game_crc.py <scratch dir> [--long] [--no-run] [--jobs N] [replay.rep ...]
       gen_game_crc.py <scratch dir> --window A:B [--objects 519,520] replay.rep
       gen_game_crc.py <scratch dir> --window A:B --rng replay.rep
       gen_game_crc.py <scratch dir> --window A:B --heap replay.rep

`--window` leaves the objects' transfers at every frame of A..B (the point of the frame
where `getCRC` would run), for `scripts/obj_trace.py`; `ZH_WINDOW`/`ZH_OBJECTS` carry the
range and ids to `zh_dump_objects` in `gen_game_crc.cpp`.

`ZH_ORDER=<function names>` (with `--window A:B`) logs the entries of those functions in
the frame after B into `<replay>.win/order.log` (`ZH_ORDER_FRAMES=N`: the N frames after B, a `--` line ending each). Three names also log what they were
given: `Locomotor::locoUpdate_moveTowardsPosition` (the mover's goal and distance left),
`Path::optimize` (the path's nodes before they are optimized) and
`PathfindCell::putOnSortedOpenList` (each cell joining the A* open list, with its costs). `AIGroup::add` and
`AIGroup::remove` log the object and the group; `Object::setTeam` (also `setOrRestoreTeam`, `setTemporaryTeam`) the
object and the team it is given; `Team::getTeamAsAIGroup` the team, the group and the team's first member;
`ScriptActions::doTeamGuardArea` the script's team and area names and the team that runs it.
`Weapon::positionProjectileForLaunch` the projectile, launcher, slot, barrel and the launcher's first turret angle and pitch;
`AIUpdateInterface::requestPath` the destination asked for and whether it is final; with `ZH_ORDER_PATH=1`, `AIUpdateInterface::update` also logs the object's optimized path nodes, its cached point on the path and `s_useFixedPathfinding`; `AIAttackState::update` (with `ZH_ORDER_OBJECT`) the owner and the goal it is called with; `Thing::setTransformMatrix` (with `ZH_ORDER_OBJECT`) the object's new matrix; `W3DModelDraw::getProjectileLaunchOffset` the set bits of the
model condition it is asked about.
`Pathfinder::processPathfindQueue` the queue's head, tail and ids; `AI::findClosestEnemy` (with `ZH_ORDER_OBJECT`) the seeker, range and
qualifiers; `Object::getAbleToAttackSpecificObject` (with `ZH_ORDER_OBJECT`) the attacker and, in an indented line, what the call answers.
`Pathfinder::adjustDestination` (with `ZH_ORDER_OBJECT`) the unit, the destination it is given and eight callers;
`Pathfinder::checkForAdjust` and `Pathfinder::checkDestination` (with `ZH_ORDER_OBJECT`) the cell tried and, for
`checkDestination`, each cell of the footprint: type, flags, zone, goal and position unit; `PartitionManager::tryPosition`
the center, ring and angle tried (the last one logged in a `findPositionAround` is the one taken).
`ZH_ORDER_EXPR=<expr>;<expr>` adds those expressions' values, evaluated in the entered function,
to each line the generic path writes (`*(unsigned long*)&this->getObject()->m_disabledMask`); a
leading `^` evaluates one in the caller's frame.
"""

import argparse
import concurrent.futures
import os
import pathlib
import shutil
import struct
import subprocess
import sys

import gen_game_start as start

ROOT = pathlib.Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "docs/golden_vectors/GameCrc.json"
LAST_FRAME = 3000
LONG_GOLDEN = ROOT / "docs/golden_vectors/GameCrcLong.json"
# Past the end of any replay: the engine's exit ends the run.
NO_LAST_FRAME = 0x7FFFFFFF

# Runs inside lldb: at each entry of `getCRC(CRC_RECALC)` call the dumper.
DRIVER = """\
import lldb

def drive(debugger, command, result, internal_dict):
    last = int(command)
    debugger.SetAsync(False)
    target = debugger.GetSelectedTarget()
    process = target.GetProcess()
    symbol = target.FindSymbols("zh_dump_crc")[0].symbol
    address = symbol.GetStartAddress().GetLoadAddress(target)
    # At the first instruction, so that `mode` is still in its argument register.
    debugger.HandleCommand("breakpoint set --name GameLogic::getCRC --skip-prologue false")
    options = lldb.SBExpressionOptions()
    options.SetIgnoreBreakpoints(True)
    options.SetOneThreadTimeoutInMicroSeconds(1000 * 1000)
    options.SetTimeoutInMicroSeconds(120 * 1000 * 1000)
    while True:
        process.Continue()
        thread = process.GetSelectedThread()
        if (process.GetState() != lldb.eStateStopped
                or thread.GetStopReason() != lldb.eStopReasonBreakpoint):
            print("zh: stopped early")
            return
        mode = thread.GetFrameAtIndex(0).FindRegister("x1").GetValueAsUnsigned()
        if mode & 0xffffffff != 1:
            continue
        value = thread.GetFrameAtIndex(0).EvaluateExpression(
            "((unsigned(*)())0x%x)()" % address, options)
        if value.GetError().Fail():
            print("zh: %s" % value.GetError())
            return
        frame = value.GetValueAsUnsigned()
        print("zh: crc %d" % frame)
        if frame >= last:
            return


RNG = None
ORDER = []


def able_returned(frame, location, internal_dict):
    # The answer `getAbleToAttackSpecificObject` just gave (0 invalid shot ... see `CanAttackResult`).
    ORDER.append("  -> returned %d" % (frame.FindRegister("x0").GetValueAsUnsigned() & 0xffffffff))
    return False


def order_extra(frame):
    # The values of the `ZH_ORDER_EXPR` expressions in `frame`. A leading `^` evaluates one
    # in the caller's frame (the function a breakpoint on an inlined helper such as
    # `getObject` lands in).
    import os
    return "".join(" [%s = %s]" % (e, (frame.GetThread().GetFrameAtIndex(1) if e.startswith("^") else frame)
                                   .EvaluateExpression(e.lstrip("^")).GetValue())
                   for e in os.environ.get("ZH_ORDER_EXPR", "").split(";") if e.strip())


def order_hit(frame, location, internal_dict):
    # Logs which function was entered, the owner of an update module, or the callers of the
    # power change: the order in which these happen within the frame (`ZH_ORDER`).
    name = frame.GetFunctionName() or "?"
    if name.startswith(("State::getMachine", "ObjectModule::getObject", "Condition::getConditionType")):
        # The breakpoint landed in an inlined accessor at the entry: the function asked
        # about is the frame above it, and `this` is read there.
        frame = frame.GetThread().GetFrameAtIndex(1)
        name = frame.GetFunctionName() or "?"
    text = name
    import os
    want = os.environ.get("ZH_ORDER_OBJECT")
    if name.startswith(("TurretAIIdleState::update", "TurretAIHoldTurretState::", "AITNGuardIdleState::", "AITunnelNetworkGuardState::update")):
        o = frame.EvaluateExpression("(int)this->m_machine->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d nextIdleScan %d" % (name, o, frame.EvaluateExpression("(int)this->m_timestamp" if "Hold" in name else "(int)this->m_nextEnemyScanTime" if "TNGuardIdle" in name else "(int)this->m_nextIdleScan").GetValueAsSigned()))
        return False
    if name.startswith("TurretAI::updateTurretAI"):
        o = frame.EvaluateExpression("(int)this->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d sleepUntil %d smSleepTill %d" % (name, o, frame.EvaluateExpression("(int)this->m_sleepUntil").GetValueAsSigned(), frame.EvaluateExpression("(int)this->m_turretStateMachine->m_sleepTill").GetValueAsSigned())
                     + order_extra(frame))
        return False
    if name.startswith("AIUpdateInterface::update"):
        o = frame.EvaluateExpression("(int)this->m_object->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d nextMood %d queue %d" % (name, o, frame.EvaluateExpression("(int)this->m_nextMoodCheckTime").GetValueAsSigned(), frame.EvaluateExpression("(int)this->m_queueForPathFrame").GetValueAsSigned())
                     + " goalType %d waiting %d path %d loco %d state %d complete %d moving %d blocked %d blockedFrames %d stuck %d pathStamp %d" % tuple(frame.EvaluateExpression(e).GetValueAsSigned() for e in (
                         "(int)this->m_locomotorGoalType", "(int)this->m_waitingForPath", "(this->m_path != 0)", "(this->m_curLocomotor != 0)",
                         "(int)this->m_stateMachine->getCurrentStateID()", "(int)this->m_movementComplete", "(int)this->m_isMoving",
                         "(int)this->m_isBlocked", "(int)this->m_blockedFrames", "(int)this->m_isBlockedAndStuck", "(int)this->m_pathTimestamp")))
        if os.environ.get("ZH_ORDER_PATH"):
            # The object's path: the optimized nodes from the first (`m_nextOpti` chain), the
            # cached point on the path and its input, and the cache's countdown.
            node = frame.EvaluateExpression("this->m_path->m_path")
            points = []
            while node.GetValueAsUnsigned() and len(points) < 80:
                place = node.GetChildMemberWithName("m_pos")
                points.append("(%s %s)" % (place.GetChildMemberWithName("x").GetValue(),
                                           place.GetChildMemberWithName("y").GetValue()))
                node = node.GetChildMemberWithName("m_nextOpti")
            cached = frame.EvaluateExpression("this->m_path->m_cpopOut.posOnPath")
            cin = frame.EvaluateExpression("this->m_path->m_cpopIn")
            ORDER.append("path optimized nodes " + " ".join(points)
                         + " fixedPathfinding %d" % frame.EvaluateExpression("(int)s_useFixedPathfinding").GetValueAsSigned()
                         + " cpopOut (%s %s) cpopIn (%s %s) valid %d countdown %d" % (
                             cached.GetChildMemberWithName("x").GetValue(), cached.GetChildMemberWithName("y").GetValue(),
                             cin.GetChildMemberWithName("x").GetValue(), cin.GetChildMemberWithName("y").GetValue(),
                             frame.EvaluateExpression("(int)this->m_path->m_cpopValid").GetValueAsSigned(),
                             frame.EvaluateExpression("(int)this->m_path->m_cpopCountdown").GetValueAsSigned()))
        return False
    allow_frame = next((f for f in (frame.GetThread().GetFrameAtIndex(i) for i in range(9))
                        if "PartitionFilter" in (f.GetFunctionName() or "") and "::allow(" in (f.GetFunctionName() or "")), None)
    if allow_frame is not None and os.environ.get("ZH_ALLOW_ID"):
        # Which filters see the object `ZH_ALLOW_ID` (the last one to is the one that rejects it).
        other = allow_frame.EvaluateExpression("(int)objOther->m_id").GetValueAsSigned()
        if str(other) == os.environ["ZH_ALLOW_ID"] and (not ORDER or ORDER[-1] != allow_frame.GetFunctionName().split("(")[0]):
            extra = [allow_frame.EvaluateExpression(e).GetValueAsSigned() for e in (
                "(int)objOther->m_privateStatus", "(int)objOther->isEffectivelyDead()", "(int)objOther->isOffMap()", "(int)objOther->m_team->m_id")]
            ORDER.append(allow_frame.GetFunctionName().split("(")[0] + " privateStatus %d effectivelyDead %d offMap %d team %d" % tuple(extra))
            if os.environ.get("ZH_ALLOW_RELATION") and "LiveMapEnemies" in allow_frame.GetFunctionName():
                # How the filter's object sees `ZH_ALLOW_ID`, layer by layer (`Object`,
                # `Team` and `Player::getRelationship`), and the overrides each layer has.
                me, it = "this->m_obj", "objOther"
                exprs = (
                    "(int)%s->m_id" % me, "(int)%s->m_team->m_id" % me,
                    "(int)%s->m_team->getControllingPlayer()->getPlayerIndex()" % me,
                    "(int)%s->m_team->getControllingPlayer()->getPlayerIndex()" % it,
                    "(int)%s->getIsUndetectedDefector()" % me, "(int)%s->getIsUndetectedDefector()" % it,
                    "(int)%s->getRelationship(%s)" % (me, it),
                    "(int)%s->m_team->getRelationship(%s->m_team)" % (me, it),
                    "(int)%s->m_team->getControllingPlayer()->getRelationship(%s->m_team)" % (me, it),
                    "(int)%s->m_team->m_teamRelations->m_map.size()" % me,
                    "(int)%s->m_team->m_playerRelations->m_map.size()" % me,
                    "(int)%s->m_team->getControllingPlayer()->m_teamRelations->m_map.size()" % me,
                    "(int)%s->m_team->getControllingPlayer()->m_playerRelations->m_map.size()" % me)
                ORDER.append("  relation me %d team %d player %d otherPlayer %d defector %d/%d object %d team %d player %d"
                             " overrides team %d/%d player %d/%d" % tuple(
                                 allow_frame.EvaluateExpression(e).GetValueAsSigned() for e in exprs))
        return False
    if name.startswith("AttackPriorityInfo::getPriority"):
        # The template asked about (x1) and the set's name, in the order the candidates come.
        import lldb
        err = lldb.SBError()
        process = frame.GetThread().GetProcess()
        data = frame.EvaluateExpression("(unsigned long)((ThingTemplate*)$x1)->m_nameString.m_data").GetValueAsUnsigned()
        ORDER.append("%s template %s" % (name, process.ReadCStringFromMemory(data + 4, 80, err) if data else "(null)"))
        return False
    if name.startswith("PartitionManager::tryPosition"):
        # The ring and angle tried around the center (the last one logged is the one taken).
        ORDER.append("tryPosition center %s %s %s dist %s angle %s" % (
            *(frame.EvaluateExpression("((float*)$x1)[%d]" % k).GetValue() for k in range(3)),
            frame.FindRegister("s0").GetValue(), frame.FindRegister("s1").GetValue()))
        return False
    if name.startswith("Pathfinder::adjustDestination"):
        # The unit and the destination it is given.
        o = frame.EvaluateExpression("(int)obj->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d dest %s %s %s" % (name.split("(")[0], o, *(
            frame.EvaluateExpression("((float*)$x3)[%d]" % k).GetValue() for k in range(3))) + "".join(
            " <- " + (frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "?").split("(")[0]
            for i in range(1, 9)))
        return False
    check_frame = next((f for f in (frame.GetThread().GetFrameAtIndex(i) for i in range(2))
                        if (f.GetFunctionName() or "").startswith(("Pathfinder::checkForAdjust", "Pathfinder::checkDestination"))), None)
    if check_frame is not None:
        # The breakpoint can land in `getCell`, inlined at the entry.
        frame, name = check_frame, check_frame.GetFunctionName()
        # The cell tried (with `ZH_ORDER_OBJECT`, only that unit's) and, for
        # `checkDestination`, each cell it looks at: type, flags, goal and position unit, zone.
        args = [frame.EvaluateExpression(e).GetValueAsSigned() for e in (
            "obj ? (int)obj->m_id : 0", "cellX", "cellY", "(int)layer", "iRadius",
            "(int)" + ("center" if "Adjust" in name else "centerInCell"))]
        if want and str(args[0]) != want:
            return False
        text = "%s object %d cell %d %d layer %d radius %d center %d" % (name.split("(")[0], *args)
        if "Destination" in name:
            above = args[4] + (1 if args[5] else 0)
            for i in range(args[1] - args[4], args[1] + above):
                for j in range(args[2] - args[4], args[2] + above):
                    cell = "this->m_map[%d][%d]" % (i, j)
                    has = frame.EvaluateExpression("(int)(%s.m_info != 0)" % cell).GetValueAsSigned()
                    vals = [frame.EvaluateExpression("(int)%s.%s" % (cell, f)).GetValueAsSigned()
                            for f in ("m_type", "m_flags", "m_zone")]
                    units = [frame.EvaluateExpression("(int)%s.m_info->%s" % (cell, f)).GetValueAsSigned()
                             for f in ("m_goalUnitID", "m_posUnitID")] if has else [0, 0]
                    text += " [%d,%d t%d f%d z%d goal %d pos %d]" % (i, j, *vals, *units)
        ORDER.append(text)
        return False
    if name.startswith("AIHuntState::update"):
        # The hunter, its team, whether the team attacks a common target and which one it has,
        # and when the state scans next.
        owner = "((Object*)this->m_machine->m_owner)"
        values = [frame.EvaluateExpression(e) for e in (
            "(int)%s->m_id" % owner, "(int)%s->m_team->m_id" % owner,
            "(int)%s->m_team->m_proto->m_teamTemplate.m_attackCommonTarget" % owner,
            "(int)%s->m_team->m_commonAttackTarget" % owner,
            "(int)this->m_nextEnemyScanTime", "(int)this->m_huntMachine->m_goalObjectID")]
        if want and str(values[0].GetValueAsSigned()) != want:
            return False
        ORDER.append("%s owner %d team %d common %d teamTarget %d nextScan %d goal %d %s" % (
            name, *(v.GetValueAsSigned() for v in values), [v.GetError().GetCString() for v in values if v.GetError().Fail()]))
        if os.environ.get("ZH_HUNT_GOAL_PROBE"):
            # What `findClosestEnemy`'s filters would ask about the current goal (the
            # filters themselves are inlined, so no breakpoint sees them).
            goal = "((Object*)this->m_huntMachine->getGoalObject())"
            probes = [frame.EvaluateExpression(e) for e in (
                "(int)%s->getRelationship(%s)" % (owner, goal),
                "(int)%s->m_team->getRelationship(%s->m_team)" % (owner, goal),
                "(int)%s->getControllingPlayer()->getRelationship(%s->m_team)" % (owner, goal),
                "(int)%s->getAbleToAttackSpecificObject((AbleToAttackType)0, %s, (CommandSourceType)2, (WeaponSlotType)-1)" % (owner, goal),
                "(int)%s->m_privateStatus" % goal, "(int)%s->m_team->m_id" % goal,
                "(int)%s->m_status.m_bits.test(16)" % goal,
                "(int)%s->m_status.m_bits.test(17)" % goal,
                "(int)%s->m_status.m_bits.test(43)" % goal,
                "(int)%s->isEffectivelyDead()" % goal, "(int)%s->isOffMap()" % owner)]
            ORDER.append("  goal relation object %d team %d player %d canAttack %d private %d team %d stealthed %d detected %d disguised %d dead %d meOffMap %d %s" % (
                *(v.GetValueAsSigned() for v in probes), [v.GetError().GetCString()[:120] for v in probes if v.GetError().Fail()]))
        return False
    if name.startswith("AIAttackState::update"):
        # The owner and the goal object (id) the attack state is called with, and whether it
        # attacks an object (`this->` members only: the engine's functions are not callable here).
        values = [frame.EvaluateExpression(e) for e in (
            "(int)this->m_machine->m_owner->m_id", "(int)this->m_machine->m_goalObjectID",
            "(int)this->m_isAttackingObject")]
        if want and str(values[0].GetValueAsSigned()) != want:
            return False
        ORDER.append("%s owner %d goal %d attackingObject %d" % (name, *(v.GetValueAsSigned() for v in values)))
        return False
    if name.startswith("AIAttackApproachTargetState::computePath"):
        # The owner, the victim it remembers and the one it has, and the last recompute.
        values = [frame.EvaluateExpression(e) for e in (
            "(int)this->getMachineOwner()->getID()", "(float)this->m_prevVictimPos.x", "(float)this->m_prevVictimPos.y",
            "(int)this->m_approachTimestamp", "(int)this->getMachineGoalObject()->getID()",
            "(float)this->getMachineGoalObject()->getPosition()->x", "(float)this->getMachineGoalObject()->getPosition()->y",
            "(float)this->getMachineOwner()->getPosition()->x", "(float)this->getMachineOwner()->getPosition()->y",
            "(int)this->m_waitingForPath")]
        if want and str(values[0].GetValueAsSigned()) != want:
            return False
        ORDER.append("%s owner %d prev %s %s stamp %d victim %d at %s %s ours %s %s waiting %d" % (
            name, values[0].GetValueAsSigned(), values[1].GetValue(), values[2].GetValue(), values[3].GetValueAsSigned(),
            values[4].GetValueAsSigned(), values[5].GetValue(), values[6].GetValue(), values[7].GetValue(), values[8].GetValue(),
            values[9].GetValueAsSigned()))
        return False
    if name.startswith("Path::computePointOnPath"):
        try:
            # The mover, where it stands and the optimized chain of its path (nodes are read from
            # the heap; `obj` is x1 and `pos` x3).
            import lldb
            import struct as _struct
            mover = frame.EvaluateExpression("(int)((Object*)$x1)->m_id").GetValueAsSigned()
            if want and str(mover) != want:
                return False
            err = lldb.SBError()
            process = frame.GetThread().GetProcess()
            px = _struct.unpack("<ff", process.ReadMemory(frame.FindRegister("x3").GetValueAsUnsigned(), 8, err))
            chain = []
            node = frame.EvaluateExpression("(unsigned long)((Path*)$x0)->m_path").GetValueAsUnsigned()
            while node and len(chain) < 40:
                x, y = _struct.unpack("<ff", process.ReadMemory(node + int(os.environ.get("ZH_NODE_POS", "40")), 8, err))
                chain.append("(%.2f %.2f)" % (x, y))
                node = frame.EvaluateExpression("(unsigned long)((PathNode*)%d)->m_nextOpti" % node).GetValueAsUnsigned()
            ORDER.append("%s object %d pos %.4f %.4f optimized %s" % (name, mover, px[0], px[1], " ".join(chain)))
            return False
        except Exception as exc:
            ORDER.append('error %r' % (exc,))
            return False
    if name.startswith("AI::findClosestEnemy"):
        # The seeker, the range and the qualifiers it asks with.
        me = frame.EvaluateExpression("(int)((Object*)$x1)->m_id").GetValueAsSigned()
        if want and str(me) != want:
            return False
        ORDER.append("%s me %d range %s qualifiers %#x" % (name, me, frame.EvaluateExpression("(float)$s0").GetValue(),
                                                          frame.FindRegister("x2").GetValueAsUnsigned() & 0xffffffff))
        return False
    if name.startswith("Object::getAbleToAttackSpecificObject"):
        # The attacker; `able_returned` logs what the call answers (a `CanAttackResult`: 0 not
        # possible, 1 invalid shot, 2 possible after moving, 3 possible), at the first return
        # after it. The candidate is not logged (its argument registers are clobbered here).
        me = frame.EvaluateExpression("(int)((Object*)this)->m_id").GetValueAsSigned()
        if want and str(me) != want:
            return False
        ORDER.append("%s me %d" % (name, me))
        target = frame.GetThread().GetProcess().GetTarget()
        bp = target.BreakpointCreateByAddress(frame.GetThread().GetFrameAtIndex(1).GetPC())
        bp.SetOneShot(True)
        bp.SetScriptCallbackFunction(__name__ + ".able_returned")
        return False
    if name.startswith("AIGuardReturnState::update"):
        o = frame.EvaluateExpression("(int)this->m_machine->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d nextReturnScanTime %s" % (
            name, o, frame.EvaluateExpression("(int)this->m_nextReturnScanTime").GetValue()))
        return False
    if name.startswith(("AIInternalMoveToState::update", "AIMoveToState::update",
                        "AIFollowPathState::update")):
        # A movement state: the unit it moves, and the timers the update reads.
        o = frame.EvaluateExpression("(int)this->m_machine->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        extra = ""
        if name.startswith("AIInternalMoveToState"):
            extra = " waitingForPath %s pathTimestamp %s" % (
                frame.EvaluateExpression("(int)this->m_waitingForPath").GetValue(),
                frame.EvaluateExpression("(int)this->m_pathTimestamp").GetValue())
        callers = " <- ".join((frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "?") for i in range(1, int(os.environ.get("ZH_ORDER_DEPTH", "4")) + 1))
        ORDER.append("%s object %d%s <- %s" % (name, o, extra, callers))
        return False
    if name.startswith("StateMachine::internalSetState"):
        # A state machine of this unit entering a state: the new state's id, the machine's
        # name and the one it leaves.
        o = frame.EvaluateExpression("(int)this->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d machine %s new %s from %s" % (
            name, o, frame.EvaluateExpression("this->m_name.m_data->m_ascii").GetSummary(),
            frame.EvaluateExpression("(int)newStateID").GetValue(),
            frame.EvaluateExpression("(int)(this->m_currentState ? this->m_currentState->m_ID : -1)").GetValue())
            + (" <- " + " <- ".join((frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "?")
                                    for i in range(1, int(os.environ.get("ZH_ORDER_DEPTH", "0")) + 1))
               if os.environ.get("ZH_ORDER_DEPTH") else ""))
        return False
    if name.startswith("ScriptConditions::evaluateCondition"):
        # The condition's type (`Condition::ConditionType`) of each evaluation, with the team
        # whose generic script it is when called from `Team::updateGenericScripts`.
        ORDER.append("%s type %s" % (name, frame.EvaluateExpression("(int)pCondition->m_conditionType").GetValue()))
        return False
    if name.startswith("ExitConditions::shouldExit"):
        # A guard's exit conditions: the owner it is asked for, the conditions, the center and
        # radius it measures from, and the goal object's id and place.
        o = frame.EvaluateExpression("(int)machine->m_owner->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        vals = [frame.EvaluateExpression(e).GetValue() for e in (
            "(int)this->m_conditionsToConsider", "(float)this->m_center.x", "(float)this->m_center.y",
            "(float)this->m_radiusSqr", "(int)machine->getGoalObject()->m_id",
            "(float)machine->getGoalObject()->getPosition()->x", "(float)machine->getGoalObject()->getPosition()->y")]
        ORDER.append("%s object %d conditions %s center %s %s radiusSqr %s goal %s at %s %s" % ((name, o) + tuple(vals)))
        return False
    if name.startswith(("AIUpdateInterface::setLocomotorGoal", "AIUpdateInterface::doLocomotor", "AIUpdateInterface::setCompletedWaypoint")):
        o = frame.EvaluateExpression("(int)this->m_object->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        callers = " <- ".join((frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "?") for i in range(1, int(os.environ.get("ZH_ORDER_DEPTH", "4")) + 1))
        ORDER.append("%s object %d <- %s" % (name, o, callers))
        return False
    if name.startswith("Locomotor::locoUpdate_maintainCurrentPosition"):
        o = frame.EvaluateExpression("(int)obj->m_id").GetValueAsSigned()
        if want and str(o) != want:
            return False
        ORDER.append("%s object %d" % (name, o))
        return False
    if want:
        # Only the entries whose object (`this`, or the owner of `this`) has this id.
        expr = "(int)((Object*)this)->m_id" if name.startswith(("Object::", "Thing::")) else "(int)this->getObject()->getID()"
        value = frame.EvaluateExpression(expr)
        if value.GetError().Success() and str(value.GetValueAsSigned()) != want:
            return False
    # `ZH_ORDER_EXPR`: expressions (separated by `;`) evaluated in the entered frame.
    extra = order_extra(frame)
    mover_frame = next((f for f in (frame.GetThread().GetFrameAtIndex(i) for i in range(3))
                        if "locoUpdate_moveTowardsPosition" in (f.GetFunctionName() or "")), None)
    if "putOnSortedOpenList" in name:
        # A cell joining the search's open list: where it is and what it costs so far.
        def field(expr):
            return frame.EvaluateExpression("(int)this->m_info->" + expr).GetValueAsSigned()
        text = "open %d %d total %d so_far %d" % (field("m_pos.x"), field("m_pos.y"),
                                                  field("m_totalCost"), field("m_costSoFar"))
        ORDER.append(text)
        return False
    if name.startswith("Path::") and any(
            "Path::optimize" in (frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "")
            for i in range(2)):
        # The path's nodes before it is optimized, from the first to the last (the
        # breakpoint can land in `getFirstNode`, inlined at the entry).
        node = frame.EvaluateExpression("this->m_path")
        points = []
        while node.GetValueAsUnsigned() and len(points) < 80:
            place = node.GetChildMemberWithName("m_pos")
            points.append("(%s %s)" % (place.GetChildMemberWithName("x").GetValue(),
                                       place.GetChildMemberWithName("y").GetValue()))
            node = node.GetChildMemberWithName("m_next")
        text += " nodes " + " ".join(points)
    elif mover_frame is not None:
        # The mover, its goal and the distance left on the path. The breakpoint can land
        # in a function inlined at the entry, so the arguments come from the real frame.
        def number(expr, kind):
            value = mover_frame.EvaluateExpression(expr)
            return value.GetValueAsSigned() if kind == "i" else float(value.GetValue() or "nan")
        mover = number("(int)obj->getID()", "i")
        want = os.environ.get("ZH_ORDER_OBJECT")
        if want and str(mover) != want:
            return False
        text += " object %d goal %s %s on_path %s speed %s" % (
            mover, number("goalPos.x", "f"), number("goalPos.y", "f"),
            number("onPathDistToGoal", "f"), number("desiredSpeed", "f"))
    elif "update" in name:
        owner = frame.EvaluateExpression("(int)this->getObject()->getID()")
        text += " object %d" % owner.GetValueAsSigned()
    else:
        if name.startswith("AIUpdateInterface::requestPath"):
            # The destination the state asks for (the second argument, x1, points at it).
            text += " destination %s %s %s final %d" % (
                *(frame.EvaluateExpression("((float*)$x1)[%d]" % i).GetValue() for i in range(3)),
                frame.FindRegister("x2").GetValueAsUnsigned() & 0xff)
        elif "queueForPath" in name or "requestAttackPath" in name:
            text += " id %d" % (frame.FindRegister("x1").GetValueAsUnsigned() & 0xffffffff)
        elif name.startswith(("Object::getRelationship", "AIUpdateInterface::isAttacking", "AIUpdateInterface::isBusy", "AIUpdateInterface::isMoving")):
            # `this` (and the other object, for a relationship) by id.
            ids = [frame.EvaluateExpression("(int)((Object*)this)->m_id" if name.startswith("Object") else "(int)this->m_object->m_id").GetValueAsSigned()]
            if name.startswith("Object"):
                ids.append(frame.EvaluateExpression("(int)((Object*)$x1)->m_id").GetValueAsSigned())
            text += " ids %s" % ids
        elif name.startswith("GarrisonContain::putObjectAtGarrisonPoint"):
            # The unit, the target, the condition and the place index (registers x1..x4).
            regs = [frame.FindRegister("x%d" % n).GetValueAsUnsigned() & 0xffffffff for n in (2, 3, 4)]
            unit = frame.EvaluateExpression("(int)((Object*)$x1)->m_id").GetValueAsSigned()
            text += " unit %d target %d condition %d place %d building %d" % (unit, regs[0], regs[1], regs[2], frame.EvaluateExpression("(int)this->getObject()->m_id").GetValueAsSigned())
            pts = []
            for i in range(40):
                f = [frame.EvaluateExpression("(float)this->m_garrisonPoint[%d][%d].%s" % (regs[1], i, c)).GetValue() for c in "xyz"]
                used = frame.EvaluateExpression("(int)(this->m_garrisonPointData[%d].object != 0)" % i).GetValueAsSigned()
                pts.append("%d:%s,%s,%s%s" % (i, f[0], f[1], f[2], "*" if used else ""))
            text += " points " + " ".join(pts)
        elif "MoveAwayFromUnit" in name or "aiMoveAwayFromUnit" in name or "Pathfinder::moveAllies" in name:
            if "moveAllies" in name:
                text += " mover %d blocked %d" % (frame.EvaluateExpression("(int)obj->m_id").GetValueAsSigned(), frame.EvaluateExpression("(int)path->m_blockedByAlly").GetValueAsSigned())
            else:
                text += " object %d from %d" % (frame.EvaluateExpression("(int)this->m_object->m_id").GetValueAsSigned(), frame.EvaluateExpression("(int)obj->m_id").GetValueAsSigned())
        elif name.startswith("Pathfinder::processPathfindQueue"):
            # The pathfind queue at the start of the frame: head, tail and the ids between.
            head = frame.EvaluateExpression("(int)this->m_queuePRHead").GetValueAsSigned()
            tail = frame.EvaluateExpression("(int)this->m_queuePRTail").GetValueAsSigned()
            ids, slot = [], head
            while slot != tail and len(ids) < 60:
                ids.append(frame.EvaluateExpression("(int)this->m_queuedPathfindRequests[%d]" % slot).GetValueAsSigned())
                slot = (slot + 1) % 512
            text += " head %d tail %d queue %s" % (head, tail, ids)
        elif "doPathfind" in name or "requestPath" in name or "aiEnter" in name or "privateEnter" in name or "privateAttackObject" in name:
            owner = frame.EvaluateExpression("(int)this->m_object->m_id")
            text += " object %d" % owner.GetValueAsSigned()
            if owner.GetError().Fail():
                text += " (%s)" % owner.GetError()
            if "privateAttackObject" in name:
                victim = frame.EvaluateExpression("(int)victim->m_id")
                text += " victim %d" % victim.GetValueAsSigned()
        elif name.startswith("GarrisonContain::attemptBestFirePointPosition"):
            # The garrisoned object, the container, and the victim's id and position (or the
            # target position) it picks a fire point for.
            fields = ["(int)source->m_id", "(int)this->m_object->m_id"]
            if "Coord3D" in name:
                fields += ["(float)targetPos->x", "(float)targetPos->y", "(float)targetPos->z"]
            else:
                fields += ["(int)victim->m_id", "(float)victim->getPosition()->x",
                           "(float)victim->getPosition()->y", "(float)victim->getPosition()->z"]
            text += " source %s container %s target %s" % (
                *(frame.EvaluateExpression(f).GetValue() for f in fields[:2]),
                [frame.EvaluateExpression(f).GetValue() for f in fields[2:]])
        elif "getPlayerStructureBounds" in name:
            # The player whose structures are measured.
            text += " player %d" % (frame.FindRegister("x2").GetValueAsUnsigned() & 0xffffffff)
        elif "processBaseBuilding" in name:
            # The player's build list, head first: place, rebuilds left, priority and object.
            node = frame.EvaluateExpression("this->m_player->m_pBuildList")
            entries = []
            while node.GetValueAsUnsigned() and len(entries) < 60:
                place = node.GetChildMemberWithName("m_location")
                entries.append("(%s %s rebuilds %s priority %s object %s)" % (
                    place.GetChildMemberWithName("x").GetValue(), place.GetChildMemberWithName("y").GetValue(),
                    node.GetChildMemberWithName("m_numRebuilds").GetValue(),
                    node.GetChildMemberWithName("m_priorityBuild").GetValue(),
                    node.GetChildMemberWithName("m_objectID").GetValue()))
                node = node.GetChildMemberWithName("m_nextBuildList")
            text += " list " + " ".join(entries)
        elif "addToPriorityBuildList" in name or "buildObjectNow" in name or "findDozer" in name or "isLocationLegalToBuild" in name:
            # Where a structure is queued or built: the `Coord3D` argument.
            import lldb, struct
            process = frame.GetThread().GetProcess()
            register = ("x3" if "buildObjectNow" in name else
                        "x1" if "findDozer" in name or "isLocationLegalToBuild" in name else "x2")
            err = lldb.SBError()
            at = frame.FindRegister(register).GetValueAsUnsigned()
            text += " at %s" % ", ".join("%.4f" % struct.unpack("<f", process.ReadMemory(at + 4 * i, 4, err))[0]
                                         for i in range(3))
        elif name.startswith("Weapon::positionProjectileForLaunch"):
            # The projectile, the launcher (by id), the slot and barrel, and the angle and
            # pitch of the launcher's first turret.
            fields = ["(int)projectile->m_id", "(int)launcher->m_id", "(int)wslot", "(int)specificBarrelToUse",
                      "(float)launcher->m_ai->m_turretAI[0]->m_angle", "(float)launcher->m_ai->m_turretAI[0]->m_pitch"]
            vals = [frame.EvaluateExpression(f) for f in fields]
            text += " projectile %d launcher %d slot %d barrel %d turret angle %s pitch %s" % (
                vals[0].GetValueAsSigned(), vals[1].GetValueAsSigned(), vals[2].GetValueAsSigned(),
                vals[3].GetValueAsSigned(), vals[4].GetValue(), vals[5].GetValue())
        elif name.startswith(("Module::getModuleData", "W3DModelDraw::getProjectileLaunchOffset")):
            # The model condition flags it is asked about, as the words of the bit set.
            thread = frame.GetThread()
            owner = next((f for f in (thread.GetFrameAtIndex(i) for i in range(0, 4))
                          if (f.GetFunctionName() or "").startswith("W3DModelDraw::getProjectileLaunchOffset")), None)
            if owner is None:
                return False
            bits = owner.EvaluateExpression("condition.m_bits")
            text += " condition bits set %s" % [k for k in range(bits.GetNumChildren()) if bits.GetChildAtIndex(k).GetValue() == "true"]
        elif name.startswith("checkTerrainExtreme"):
            # A cell on a terrain-extreme line: its coordinates and its cached highest ground.
            vals = [frame.EvaluateExpression(f) for f in
                    ("(int)cell->m_cellX", "(int)cell->m_cellY", "(float)cell->m_hiTerrainZ")]
            text += " cell %d %d hi %s" % (vals[0].GetValueAsSigned(), vals[1].GetValueAsSigned(), vals[2].GetValue())
        elif name.startswith(("Thing::setTransformMatrix", "Object::setTransformMatrix")):
            # The object and the 3x4 matrix it is given (rows of the `Matrix3D`).
            import lldb, struct
            process = frame.GetThread().GetProcess()
            err = lldb.SBError()
            object_id = frame.EvaluateExpression("(int)((Object*)this)->m_id").GetValueAsSigned()
            if want and str(object_id) != want:
                return False
            at = frame.FindRegister("x1").GetValueAsUnsigned()
            text += " object %d matrix %s" % (object_id, ", ".join(
                "%.6f" % struct.unpack("<f", process.ReadMemory(at + 4 * i, 4, err))[0] for i in range(12)))
            # From a dumb projectile's update, its flight path: the victim, the step and the ends.
            caller = frame.GetThread().GetFrameAtIndex(1)
            if (caller.GetFunctionName() or "").startswith("DumbProjectileBehavior::update"):
                fields = ["(int)this->m_currentFlightPathStep", "(int)this->m_victimID"]
                for end in ("m_flightPathStart", "m_flightPathEnd"):
                    fields += ["(float)this->%s.%s" % (end, axis) for axis in "xyz"]
                vals = [caller.EvaluateExpression(f) for f in fields]
                text += " step %s victim %s start %s end %s" % (
                    vals[0].GetValue(), vals[1].GetValue(),
                    [v.GetValue() for v in vals[2:5]], [v.GetValue() for v in vals[5:8]])
        elif name.startswith("Thing::setOrientation"):
            # The object and the angle it is given (`s0`).
            object_id = frame.EvaluateExpression("(int)((Object*)this)->m_id").GetValueAsSigned()
            if want and str(object_id) != want:
                return False
            text += " object %d angle %s" % (object_id, frame.FindRegister("s0").GetValue())
        elif name.startswith(("Object::setTeam", "Object::setOrRestoreTeam", "Object::setTemporaryTeam")):
            # The object and the team it joins (`team` is null for none).
            text += " object %d team %d" % (
                frame.EvaluateExpression("(int)this->m_id").GetValueAsSigned(),
                frame.EvaluateExpression("(int)(team ? team->m_id : -1)").GetValueAsSigned())
        elif name.startswith("Team::getTeamAsAIGroup"):
            # The team whose members go into the group.
            head = frame.EvaluateExpression("(int)(this->m_dlinkhead_TeamMemberList.m_head ? "
                                            "this->m_dlinkhead_TeamMemberList.m_head->m_id : -1)")
            text += " team %d group %d first member %d" % (
                frame.EvaluateExpression("(int)this->m_id").GetValueAsSigned(),
                frame.EvaluateExpression("(int)pAIGroup->m_id").GetValueAsSigned(),
                head.GetValueAsSigned())
        elif "doTeamGuardArea" in name:
            # The team and the area the script names.
            import lldb
            process = frame.GetThread().GetProcess()
            words = []
            for register in ("x1", "x2"):
                err = lldb.SBError()
                data = process.ReadPointerFromMemory(frame.FindRegister(register).GetValueAsUnsigned(), err)
                words.append(process.ReadCStringFromMemory(data + 4, 80, err))
            text += " team %r area %r" % tuple(words)
            caller = next((f for f in (frame.GetThread().GetFrameAtIndex(i) for i in range(1, 8))
                           if "Team::updateState" in (f.GetFunctionName() or "")), None)
            if caller is not None:
                text += " calling team %d" % caller.EvaluateExpression("(int)this->m_id").GetValueAsSigned()
        elif name in ("AIGroup::add(Object*)", "AIGroup::remove(Object*)"):
            # The member and the group it is given to or taken from.
            member = frame.EvaluateExpression("(int)obj->m_id")
            group = frame.EvaluateExpression("(int)this->m_id")
            text += " object %d group %d" % (member.GetValueAsSigned(), group.GetValueAsSigned())
        elif "::onEnter" in name or "getMachineOwner" in name or "StateMachine::setState" in name:
            # A state's or a state machine's owner: the object the machine belongs to.
            owner = frame.EvaluateExpression("(int)this->getOwner()->getID()" if "StateMachine::" in name
                                             else "(int)this->getMachineOwner()->getID()")
            text += " object %d" % owner.GetValueAsSigned()
        text += " <- " + " <- ".join((frame.GetThread().GetFrameAtIndex(i).GetFunctionName() or "?")
                                     for i in range(1, int(os.environ.get("ZH_ORDER_DEPTH", "4")) + 1))
    ORDER.append(text + extra)
    return False


def _bits(frame, name, real):
    # The 32 bits of an argument or result: a float register's, or the low half of x.
    import lldb
    if real:
        err = lldb.SBError()
        return frame.FindRegister("v" + name).GetData().GetUnsignedInt32(err, 0)
    return frame.FindRegister("x" + name).GetValueAsUnsigned() & 0xffffffff


def _where(frame):
    name = frame.GetFunctionName() or frame.GetSymbol().GetName() or "?"
    name = name.split("(")[0]
    line = frame.GetLineEntry().GetLine()
    return "%s:%d" % (name, line) if line else name


def rng_enter(frame, real):
    # At the first instruction of GetGameLogicRandomValue[Real]: the arguments are in
    # their registers, `lr` is the return address and frames 1 to 3 the callers.
    import lldb
    lr = frame.FindRegister("lr").GetValueAsUnsigned()
    thread = frame.GetThread()
    where = []
    if not real:
        pointer = frame.FindRegister("x2").GetValueAsUnsigned()
        err = lldb.SBError()
        text = RNG.target.GetProcess().ReadCStringFromMemory(pointer, 200, err) if pointer else ""
        where.append("%s:%d" % (text.rsplit("/", 1)[-1], frame.FindRegister("x3").GetValueAsUnsigned() & 0xffffffff))
    else:
        pointer = frame.FindRegister("x0").GetValueAsUnsigned()
        err = lldb.SBError()
        text = RNG.target.GetProcess().ReadCStringFromMemory(pointer, 200, err) if pointer else ""
        where.append("%s:%d" % (text.rsplit("/", 1)[-1], frame.FindRegister("x1").GetValueAsUnsigned() & 0xffffffff))
    for i in (1, 2, 3):
        caller = thread.GetFrameAtIndex(i)
        pc = caller.GetPC()
        if pc not in RNG.sites:
            RNG.sites[pc] = _where(caller)
        where.append(RNG.sites[pc])
    RNG.pending[lr] = ["r" if real else "i", _bits(frame, "0", real), _bits(frame, "1", real),
                       " < ".join(where)]
    if lr not in RNG.returns:
        bp = RNG.target.BreakpointCreateByAddress(lr)
        bp.SetScriptCallbackFunction(__name__ + ".rng_return")
        RNG.returns[lr] = bp
    return False


def rng_enter_int(frame, location, internal_dict):
    return rng_enter(frame, False)


def rng_enter_real(frame, location, internal_dict):
    return rng_enter(frame, True)


def rng_return(frame, location, internal_dict):
    entry = RNG.pending.pop(frame.GetPC(), None)
    if entry is not None:
        RNG.log.append(entry + [_bits(frame, "0", entry[0] == "r")])
    return False


class RngLog:
    def __init__(self, debugger, target):
        self.target, self.pending, self.returns, self.sites, self.log = target, {}, {}, {}, []
        for name, callback in (("GetGameLogicRandomValue", "rng_enter_int"),
                               ("GetGameLogicRandomValueReal", "rng_enter_real")):
            debugger.HandleCommand("breakpoint set --name %s --skip-prologue false" % name)
            target.GetBreakpointAtIndex(target.GetNumBreakpoints() - 1).SetScriptCallbackFunction(
                __name__ + "." + callback)

    def flush(self, frame, seed):
        # Writes the draws since the last stop as `f<frame>.rng`, in the port's layout.
        import os
        lines = ["seed\\t%08x" % seed]
        for n, (kind, lo, hi, where, result) in enumerate(self.log):
            lines.append("draw\\t%d\\t%s\\t%08x\\t%08x\\t%08x\\t%s" % (n, kind, lo, hi, result, where))
        with open(os.path.join(os.environ["ZH_CRC_DIR"], "f%04d.rng" % frame), "w") as out:
            out.write("\\n".join(lines) + "\\n")
        self.log = []



def trace_order(debugger, process, target, line):
    # From the stop before the frame's module updates to the same stop of the next frame,
    # logs (into `order.log`) the entries of the functions in `ZH_ORDER` (comma separated).
    import os
    debugger.HandleCommand("breakpoint delete")
    for name in os.environ["ZH_ORDER"].split(","):
        bp = target.BreakpointCreateByName(name)
        bp.SetScriptCallbackFunction(__name__ + ".order_hit")
    debugger.HandleCommand("breakpoint set --file GameLogic.cpp --line %d" % line)
    # `ZH_ORDER_FRAMES=N` logs N frames, a `--` line between them.
    for _ in range(int(os.environ.get("ZH_ORDER_FRAMES", "1"))):
        process.Continue()
        ORDER.append("--")
    with open(os.path.join(os.environ["ZH_CRC_DIR"], "order.log"), "w") as out:
        out.write("\\n".join(ORDER) + "\\n")


def window(debugger, command, result, internal_dict):
    # `lo hi line`: dumps the objects at the CRC point of every frame in lo..hi. Runs to
    # the checkpoint `getCRC` takes in the last hundred frames before `lo` (the
    # breakpoint there costs one stop in a hundred frames), then stops at `line` of
    # `GameLogic::update`, where it works out whether a CRC is due, once per frame.
    lo, hi, line = (int(word) for word in command.split())
    global RNG
    import os
    rng = os.environ.get("ZH_RNG")
    dump = "zh_frame" if rng else "zh_dump_objects"
    if os.environ.get("ZH_HEAP"):
        dump = "zh_dump_heap"
    debugger.SetAsync(False)
    target = debugger.GetSelectedTarget()
    process = target.GetProcess()

    def address(name):
        symbol = target.FindSymbols(name)[0].symbol
        return symbol.GetStartAddress().GetLoadAddress(target)

    options = lldb.SBExpressionOptions()
    options.SetIgnoreBreakpoints(True)
    options.SetOneThreadTimeoutInMicroSeconds(1000 * 1000)
    options.SetTimeoutInMicroSeconds(120 * 1000 * 1000)

    def call(name):
        thread = process.GetSelectedThread()
        value = thread.GetFrameAtIndex(0).EvaluateExpression(
            "((unsigned(*)())0x%x)()" % address(name), options)
        if value.GetError().Fail():
            print("zh: %s" % value.GetError())
            return None
        return value.GetValueAsUnsigned()

    def stopped():
        thread = process.GetSelectedThread()
        return (process.GetState() == lldb.eStateStopped
                and thread.GetStopReason() == lldb.eStopReasonBreakpoint)

    if lo > 99:
        debugger.HandleCommand("breakpoint set --name GameLogic::getCRC --skip-prologue false")
    frame = 0
    while lo > 99 and frame < lo - 99:
        process.Continue()
        if not stopped():
            print("zh: stopped early")
            return
        thread = process.GetSelectedThread()
        if thread.GetFrameAtIndex(0).FindRegister("x1").GetValueAsUnsigned() & 0xffffffff != 1:
            continue
        frame = call("zh_frame")
        if frame is None:
            return
    if lo > 99:
        # Stopped where `getCRC` is entered: the state of this frame's CRC point.
        debugger.HandleCommand("breakpoint delete")
        frame = call(dump)
        print("zh: obj %s" % frame)
        if frame is None or frame >= hi:
            if os.environ.get("ZH_ORDER") and frame is not None:
                trace_order(debugger, process, target, line)
            return
        if rng:
            # The draws are logged from here on; this stop only gives the seed.
            RNG = RngLog(debugger, target)
            RNG.flush(frame, call("zh_seed"))
    if rng and RNG is None:
        RNG = RngLog(debugger, target)
    debugger.HandleCommand("breakpoint set --file GameLogic.cpp --line %d" % line)
    while True:
        process.Continue()
        if not stopped():
            print("zh: stopped early")
            return
        frame = call(dump)
        if frame is None:
            return
        if rng:
            RNG.flush(frame, call("zh_seed"))
        print("zh: obj %d" % frame)
        if frame >= hi:
            if os.environ.get("ZH_ORDER"):
                trace_order(debugger, process, target, line)
            return
"""


def replay_frames(replay: str, home: pathlib.Path | None) -> int:
    """The frame count of a replay's header: after `GENREP` and two 32-bit times."""
    folder = home / start.REPLAYS.relative_to(pathlib.Path.home()) if home else start.REPLAYS
    data = (folder / replay).read_bytes()[:18]
    if data[:6] != b"GENREP":
        raise SystemExit(f"{replay}: not a replay")
    return struct.unpack_from("<I", data, 14)[0]


def lldb_play(dylib: pathlib.Path, driver: pathlib.Path, replay: str, out: pathlib.Path,
              env: dict, command: str) -> subprocess.CompletedProcess:
    """Starts the stock engine on `replay` under lldb, loads the dumper and runs the
    driver `command` (`zh_drive` or `zh_window`); the output is left in `out/lldb.log`."""
    commands = [
        # The first call of a game only asks to be run again; the second loads.
        "breakpoint set --name GameLogic::tryStartNewGame",
        "run",
        "continue",
        "breakpoint disable",
        "thread step-out",
        f"process load {dylib}",
        f"command script import {driver}",
        f"command script add -f {driver.stem}.drive zh_drive",
        f"command script add -f {driver.stem}.window zh_window",
        command,
        "kill",
        "quit",
    ]
    argv = ["lldb", "--batch"]
    for item in commands:
        argv += ["-o", item]
    argv += ["-k", "bt 15", "-k", "quit", "-o", "quit", "--", str(start.BINARY), "-headless",
             "-assetPath", str(start.ASSETS), "-ignoreReplaySyncErrors", "-replay", replay]
    done = subprocess.run(argv, env=env, cwd=start.BINARY.parent, capture_output=True,
                          text=True, errors="replace", timeout=4 * 3600)
    (out / "lldb.log").write_text(done.stdout + done.stderr)
    return done


def fresh_run(out: pathlib.Path, home: pathlib.Path | None) -> dict:
    """Empties `out`; the environment of a stock run that writes its dumps there."""
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    env = dict(os.environ)
    if home:
        env["HOME"] = str(home)
    env.update(SDL_VIDEODRIVER="dummy", SDL_AUDIODRIVER="dummy",
               CNC_GENERALS_ZH_PATH=str(start.ASSETS), ZH_CRC_DIR=str(out))
    env.pop("ZH_DUMP_PATH", None)
    return env


def checkpoint_line() -> int:
    """The line of `GameLogic::update` where it works out whether a CRC is due: reached
    once per frame, after what the reference does before it takes one."""
    source = (start.ROOT / "vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/"
              "System/GameLogic.cpp").read_text(errors="replace").splitlines()
    return next(n for n, text in enumerate(source, 1)
                if text.strip().startswith("Bool generateForMP ="))


def run_window(dylib: pathlib.Path, driver: pathlib.Path, replay: str, out: pathlib.Path,
               home: pathlib.Path | None, lo: int, hi: int, objects: list[int],
               rng: bool = False, heap: bool = False) -> list[int]:
    """Plays one game to frame `hi`, dumping `objects` (all if empty) at every frame of
    `lo..hi` into `out`, in the layout of the checkpoint dumps. Returns the frames."""
    env = fresh_run(out, home)
    env["ZH_WINDOW"] = f"{lo}:{hi}"
    env["ZH_OBJECTS"] = ",".join(map(str, objects))
    if not objects:
        env.pop("ZH_OBJECTS")
    if rng:
        env["ZH_RNG"] = "1"
    if heap:
        env["ZH_HEAP"] = "1"
    done = lldb_play(dylib, driver, replay, out, env,
                     f"zh_window {lo} {hi} {checkpoint_line()}")
    frames = sorted(int(p.stem[1:]) for p in out.glob("f*.rng" if rng else "f*.heap" if heap else "f*.txt"))
    if not frames or frames[-1] < hi:
        sys.stderr.write(done.stdout[-3000:] + done.stderr[-3000:])
        raise SystemExit(f"{replay}: stopped before frame {hi}")
    return frames


def run_game(dylib: pathlib.Path, driver: pathlib.Path, replay: str,
             out: pathlib.Path, home: pathlib.Path | None, long: bool = False,
             stop: int | None = None, allow_short: bool = False) -> int | None:
    """Plays one game. A game that ends before its replay's end (a side won, say) is an
    error unless `allow_short`, which returns its last checkpoint instead."""
    env = fresh_run(out, home)
    done = lldb_play(dylib, driver, replay, out, env,
                     f"zh_drive {stop or (NO_LAST_FRAME if long else LAST_FRAME)}")
    frames = [int(line.split()[2]) for line in done.stdout.splitlines()
              if line.startswith("zh: crc ")]
    # A whole replay takes its last checkpoint less than an interval before its end.
    wanted = stop or (replay_frames(replay, home) - 200 if long else LAST_FRAME)
    short = None
    if not frames or frames[-1] < wanted:
        if not (allow_short and frames):
            sys.stderr.write(done.stdout[-3000:] + done.stderr[-3000:])
            raise SystemExit(f"{replay}: stopped before frame {wanted}")
        short = frames[-1]
    for frame in frames:
        rows = dict(row.split(b"\t")[:2] for row in
                    (out / f"f{frame:04}.txt").read_bytes().split(b"\n")[:-1]
                    if not row.startswith(b"obj\t"))
        if rows[b"deep.ai"] != rows[b"engine"]:
            raise SystemExit(f"{replay} frame {frame}: the dumper has {rows[b'deep.ai']}, "
                             f"the engine {rows[b'engine']}")
    return short


def fnv(data: bytes) -> int:
    value = 0xCBF29CE484222325
    for byte in data:
        value = ((value ^ byte) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def runs(ids) -> str:
    """Ids as `first-last` runs of consecutive falling or rising numbers."""
    found = []
    for number in ids:
        if found:
            first, last = found[-1]
            step = number - last
            if abs(step) == 1 and (first == last or (last - first) * step > 0):
                found[-1] = (first, number)
                continue
        found.append((number, number))
    return ",".join(str(a) if a == b else f"{a}-{b}" for a, b in found) or "-"


def frame_line(out: pathlib.Path, frame: int, long: bool = False) -> str:
    sections = {}
    ids = []
    for row in (out / f"f{frame:04}.txt").read_bytes().split(b"\n")[:-1]:
        cells = row.split(b"\t")
        if cells[0] == b"obj":
            ids.append(cells[1])
        else:
            sections[cells[0].decode()] = cells[1].decode()
    # An object's own transfers: each one's bytes, ended by a newline.
    own = {key: bytearray() for key in ids}
    after = {name: bytearray() for name in
             (b"seed", b"partition", b"players", b"pathfinder", b"aidata", b"aigroups")}
    ai = []
    for row in (out / f"f{frame:04}.chunks").read_bytes().split(b"\n")[:-1]:
        section, key, data = row.split(b"\t")
        if section == b"objects":
            if key in own:
                own[key] += data + b"\n"
        elif section == b"ai":
            ai.append(data)
        else:
            after[section] += data + b"\n"
    # The AI section's three parts, each begun by its marker's length and text.
    part = b"pathfinder"
    for i, data in enumerate(ai):
        following = ai[i + 1] if i + 1 < len(ai) else b""
        if following == b"MARKER:TAiData".hex().encode():
            part = b"aidata"
        elif following == b"MARKER:AIGroup".hex().encode():
            part = b"aigroups"
        after[part] += data + b"\n"
    words = [str(frame)]
    words += [sections[f"{form}.{name}"] for form in ("deep", "plain")
              for name in ("objects", "seed", "partition", "players", "ai")]
    if long:
        words.append(str(len(ids)))
        words.append(f"{fnv(b''.join(i + bytes([10]) for i in ids)) & 0xFFFFFFFF:08x}")
        words.append(f"{fnv(b''.join(bytes(own[i]) for i in ids)) & 0xFFFFFFFF:08x}")
    else:
        words.append(runs([int(i) for i in ids]))
        words.append("".join(f"{fnv(bytes(own[i])) & 0xFFFF:04x}" for i in ids) or "-")
    words += [f"{fnv(bytes(data)) & 0xFFFFFFFF:08x}" for data in after.values()]
    return " ".join(words)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("scratch", type=pathlib.Path)
    parser.add_argument("replays", nargs="*")
    parser.add_argument("--long", action="store_true", help="each replay to its end")
    parser.add_argument("--no-run", action="store_true", help="summarize existing dumps")
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--window", help="A:B: dump objects at every frame of A..B (no CRC "
                        "rows) into <scratch>/<replay>.win, instead of the checkpoints")
    parser.add_argument("--objects", default="", help="with --window, the object ids "
                        "(comma separated; default every object)")
    parser.add_argument("--rng", action="store_true", help="with --window, log the logic "
                        "random draws (not the objects) into <scratch>/<replay>.rng")
    parser.add_argument("--heap", action="store_true", help="with --window, dump the sleepy "
                        "update heap (not the objects) into <scratch>/<replay>.heap")
    parser.add_argument("--stop", type=int, help="end each named replay's run at this frame")
    args = parser.parse_args()
    if args.window and not args.replays:
        parser.error("--window needs the replays named")
    if args.stop and not args.replays:
        parser.error("--stop cuts runs short, so it needs the replays named")
    scratch = args.scratch.resolve()
    scratch.mkdir(parents=True, exist_ok=True)
    dylib = scratch / "zh_game_crc.dylib"
    driver = scratch / "zh_crc_driver.py"
    if not args.no_run:
        start.SOURCE = pathlib.Path(__file__).resolve().with_suffix(".cpp")
        start.build_dylib(dylib)
        driver.write_text(DRIVER)
    home = scratch / "home"
    games = [(p.name, None) for p in sorted(start.REPLAYS.glob("*.rep"))]
    for name, map_name, seed, slots in start.VARIANTS:
        start.write_variant(home, name, start.variant_options(map_name, seed, slots))
        games.append((f"{name}.rep", home))
    if args.replays:
        # A replay already in the scratch home (`gen_games.py triage` puts generated
        # games there) is played from it.
        folder = home / start.REPLAYS.relative_to(pathlib.Path.home())
        games += [(r, home) for r in args.replays
                  if (folder / r).is_file() and r not in [g[0] for g in games]]
        games = [g for g in games if g[0] in args.replays]

    def one(game):
        replay, game_home = game
        out = scratch / replay.removesuffix(".rep")
        if args.window:
            lo, hi = (int(n) for n in args.window.split(":"))
            out = out.with_name(out.name + (".rng" if args.rng else ".heap" if args.heap else ".win"))
            if not args.no_run:
                run_window(dylib, driver, replay, out, game_home, lo, hi,
                           [int(n) for n in args.objects.split(",") if n], args.rng, args.heap)
            print(replay, "frames", lo, "to", hi, "in", out, flush=True)
            return []
        if not args.no_run:
            run_game(dylib, driver, replay, out, game_home, args.long, args.stop)
        frames = sorted(int(p.stem[1:]) for p in out.glob("f*.txt"))
        if not args.long:
            frames = [f for f in frames if f <= LAST_FRAME]
        lines = [f"{replay} {frame_line(out, f, args.long)}" for f in frames]
        print(replay, "checkpoints", len(frames), "last", frames[-1:], flush=True)
        return lines

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        lines = [line for found in pool.map(one, games) for line in found]
    if not args.replays:
        body = ",\n".join(f'    "{line}"' for line in lines)
        (LONG_GOLDEN if args.long else GOLDEN).write_text('{\n  "frames": [\n' + body + "\n  ]\n}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
