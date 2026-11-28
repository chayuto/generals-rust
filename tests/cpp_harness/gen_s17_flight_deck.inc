// SPDX-License-Identifier: GPL-3.0-or-later
// The `deck` mode of gen_s17_jet_ai.cpp: FlightDeckBehavior (PKT-270) on the
// unmodified reference. A carrier with JetAIUpdate jets is asked the questions of
// its ParkingPlaceBehaviorInterface directly; TheGameLogic->update() is never
// called, so FlightDeckBehavior::update is not part of the trace.
//
//   /tmp/gen docs/golden_vectors/S17_FlightDeck.json deck

static std::string deck_ini_objects() {
    std::ostringstream s;
    for (int i = 0; i < 2; ++i) {
        s << "Object S17_Deck" << i << "\n  KindOf = PRELOAD SELECTABLE VEHICLE FS_AIRFIELD\n"
          << "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\n"
          << "  Behavior = FlightDeckBehavior ModuleTag_Deck\n    NumRunways = 2\n    NumSpacesPerRunway = " << 2 + i
          << "\n";
        for (int c = 1; c <= 2; ++c) {
            const std::string r = "    Runway" + std::to_string(c);
            const std::string b = "D" + std::to_string(c);
            s << r << "Spaces = " << b << "S1 " << b << "S2" << (i ? " " + b + "S3" : std::string()) << "\n"
              << r << "Takeoff = " << b << "T1 " << b << "T2\n"
              << r << "Landing = " << b << "L1 " << b << "L2\n"
              << r << "Taxi = " << b << "X1 " << b << "X2\n"
              << r << "Creation = " << b << "C1 " << b << "C2\n";
        }
        s << "    ApproachHeight = " << 40 + 10 * i << "\n    LandingDeckHeightOffset = " << (i ? 0 : 12)
          << "\n    HealAmountPerSecond = 10\n    PayloadTemplate = " << kJets[i]
          << "\n    ParkingCleanupPeriod = 500\n    HumanFollowPeriod = 200\n    ReplacementDelay = 1000\n"
             "    DockAnimationDelay = 500\n    LaunchWaveDelay = 600\n    LaunchRampDelay = 400\n"
             "    LowerRampDelay = 900\n    CatapultFireDelay = 300\n  End\nEnd\n";
    }
    return s.str();
}

static std::string deck_bones() {
    g_bones.clear();
    std::string text;
    auto add = [&](const std::string& name) {
        Matrix3D m(true);
        const float x = between(-60.0f, 60.0f);
        const float y = between(-60.0f, 60.0f);
        const float z = between(0.0f, 8.0f);
        const float angle = between(-3.14f, 3.14f);
        m.Translate(x, y, z);
        m.Rotate_Z(angle);
        g_bones.insert({name, m});
        text += (text.empty() ? "" : ";") + name + "=";
        for (int r = 0; r < 3; ++r)
            for (int c = 0; c < 4; ++c) text += (r || c ? "," : "") + fx(m[r][c]);
    };
    for (int c = 1; c <= 2; ++c) {
        const std::string b = "D" + std::to_string(c);
        for (const char* n : {"S1", "S2", "S3", "T1", "T2", "L1", "L2", "X1", "X2", "C1", "C2"}) add(b + n);
    }
    return text;
}

static std::string points(const std::vector<Coord3D>* list) {
    if (!list) return "none";
    std::string s;
    for (const Coord3D& p : *list) s += c3(p) + "/";
    return s;
}

static std::string pp_text(const ParkingPlaceBehaviorInterface::PPInfo& i) {
    return c3(i.parkingSpace) + "/" + fx(i.parkingOrientation) + "/" + c3(i.runwayPrep) + "/" +
           c3(i.runwayStart) + "/" + c3(i.runwayEnd) + "/" + c3(i.runwayExit) + "/" + c3(i.runwayLandingStart) +
           "/" + c3(i.runwayLandingEnd) + "/" + c3(i.runwayApproach) + "/" + fx(i.runwayTakeoffDist);
}

static void collect(std::vector<ObjectID>& known) {
    std::vector<ObjectID> found;
    for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject())
        if (o->isKindOf(KINDOF_AIRCRAFT) && std::find(known.begin(), known.end(), o->getID()) == known.end())
            found.push_back(o->getID());
    std::sort(found.begin(), found.end());
    known.insert(known.end(), found.begin(), found.end());
}

static int run_deck(oracle_wp51::World& w, const char* path) {
    auto escape = [](const std::string& text) {
        std::string escaped;
        for (char c : text) escaped += c == '\n' ? std::string("\\n") : std::string(1, c);
        return escaped;
    };
    const std::string tmp = std::string(path) + ".tmp";
    FILE* out = std::fopen(tmp.c_str(), "w");
    if (!out) return 1;
    const int kScenarios = 16;
    const int kRows = 140;
    std::fprintf(out, "{\"vector_count\":%d,\"rows\":%d,\"cells\":%d,\"locomotors\":\"%s\",\"weapons\":\"%s\",\"objects\":\"%s\",\"vectors\":[\n",
                 kScenarios, kRows, kCells, escape(jet_ini_locomotors()).c_str(), escape(jet_ini_weapons()).c_str(),
                 escape(jet_ini_objects() + deck_ini_objects()).c_str());
    static OracleDrawData draw_data;
    bool first_row = true;
    for (int scenario = 0; scenario < kScenarios; ++scenario) {
        const int kind = scenario % 2;
        const UnsignedInt frame = 100 + pick(3000);
        const UnsignedInt seed = 1 + pick(1000000000);
        g_terrain->cliff.assign(kCells * kCells, '0');
        TheGameLogic->*access_member(Wp51GLFrameTag()) = frame;
        InitRandom(seed);
        TheGameLogic->setObjectIDCounter(static_cast<ObjectID>(1000 + 100 * scenario));
        Pathfinder* pf = TheAI->pathfinder();
        pf->reset();
        PathfindCellInfo::allocateCellInfos();
        pf->newMap();
        ThePartitionManager->revealMapForPlayerPermanently(1);
        ThePartitionManager->revealMapForPlayerPermanently(2);

        const std::string bones = deck_bones();
        const std::string name = "S17_Deck" + std::to_string(kind);
        const float cx = between(145.0f, 175.0f);
        const float cy = between(145.0f, 175.0f);
        const Coord3D deck_at = at(cx, cy);
        const float angle = scenario % 4 == 0 ? 0.0f : between(-3.14f, 3.14f);
        Object* field = TheThingFactory->newObject(TheThingFactory->findTemplate(name.c_str()), w.team_a);
        field->setOrientation(angle);
        field->setPosition(&deck_at);
        const ObjectID field_id = field->getID();
        Drawable* d = field->getDrawable();
        if (!d) return 6;
        Module* fake[2] = {newInstance(OracleDraw)(d, &draw_data), nullptr};
        Module** saved = (d->*access_member(DrawArrayTag()))[0];
        (d->*access_member(DrawArrayTag()))[0] = fake;
        const bool building = scenario % 4 == 3;
        if (building) field->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION));
        std::vector<ObjectID> jets;
        std::string loose;
        for (int k = 0; k < 2; ++k) {
            Object* jet = TheThingFactory->newObject(TheThingFactory->findTemplate(kJets[kind]), w.team_a);
            const float x = between(40.0f, 280.0f);
            const float y = between(40.0f, 280.0f);
            const Coord3D p = at(x, y);
            jet->setPosition(&p);
            jets.push_back(jet->getID());
            loose += (k ? ";" : "") + c3(p);
        }
        std::fprintf(out, "%s{\"s\":%d,\"frame\":%u,\"seed\":%u,\"field\":\"%s\",\"at\":\"%s\",\"angle\":\"%s\",\"building\":%d,\"kind\":\"%s\",\"loose\":\"%s\",\"bones\":\"%s\"}",
                     first_row ? "" : ",\n", scenario, static_cast<unsigned>(frame), static_cast<unsigned>(seed),
                     name.c_str(), c3(*field->getPosition()).c_str(), fx(angle).c_str(), building ? 1 : 0,
                     kJets[kind], loose.c_str(), bones.c_str());
        first_row = false;
        g_last.clear();
        ParkingPlaceBehaviorInterface* pp = nullptr;
        for (BehaviorModule** m = field->getBehaviorModules(); *m; ++m)
            if ((*m)->getParkingPlaceBehaviorInterface()) pp = (*m)->getParkingPlaceBehaviorInterface();
        if (!pp) return 5;
        UnsignedInt now = frame;
        for (int row = 0; row < kRows; ++row) {
            now += pick(8);
            TheGameLogic->*access_member(Wp51GLFrameTag()) = now;
            const int k = static_cast<int>(pick(static_cast<unsigned>(jets.size())));
            const ObjectID id = jets[k];
            Object* jet = TheGameLogic->findObjectByID(id);
            const int flag = static_cast<int>(pick(2));
            int what = static_cast<int>(pick(20));
            // Questions before the deck is built, then the first reservations.
            if (row == 0) what = 7;
            if (row == 1) what = building ? 0 : 2;
            if (building && row == 6) what = 99;
            if (!building && row == 2) what = 0;
            // Deaths are rare, and what ends many aircraft comes late.
            if (what == 9 && pick(3)) what = 7;
            if (what == 12 && row < 110) what = 10;
            if (what == 13 && row < 100) what = 15;
            // An unbuilt deck has no spaces or runways, which these two index
            // without looking: the reference crashes.
            if (building && row <= 6 && ((what == 2 && !flag) || what == 5)) what = 7;
            std::string op = num(what) + "," + num(k) + "," + num(flag);
            std::string result;
            Object* d_obj = TheGameLogic->findObjectByID(field_id);
            if (!d_obj) break;
            switch (what) {
            case 0:
            case 1: {
                ParkingPlaceBehaviorInterface::PPInfo info;
                std::memset(&info, 0, sizeof info);
                const float offset = flag ? 3.0f : 0.0f;
                const Bool got = pp->reserveSpace(id, offset, &info);
                result = num(got ? 1 : 0) + ":" + pp_text(info);
                break;
            }
            case 2: result = num(pp->reserveRunway(id, flag) ? 1 : 0); break;
            case 3: pp->releaseRunway(id); break;
            case 4: result = num(pp->getRunwayIndex(id)) + "," + num(pp->getRunwayCount()); break;
            case 5: {
                const int r = static_cast<int>(pick(2));
                op += "," + num(r);
                result = num(static_cast<int>(pp->getRunwayReservation(
                    r, flag ? RESERVATION_LANDING
                            : RESERVATION_TAKEOFF)));
                break;
            }
            case 6: {
                ParkingPlaceBehaviorInterface::PPInfo info;
                std::memset(&info, 0, sizeof info);
                pp->calcPPInfo(id, &info);
                result = pp_text(info);
                break;
            }
            case 7:
                result = num(pp->hasReservedSpace(id) ? 1 : 0) + "," + num(pp->getSpaceIndex(id)) + "," +
                         num(pp->hasAvailableSpaceFor(jet ? jet->getTemplate() : nullptr) ? 1 : 0) + "," +
                         fx(pp->getApproachHeight()) + "," + fx(pp->getLandingDeckHeightOffset()) + "," +
                         num(pp->shouldReserveDoorWhenQueued(nullptr) ? 1 : 0);
                break;
            case 8:
                if (jet) pp->setHealee(jet, flag);
                break;
            case 9:
                if (jet && !jet->isEffectivelyDead()) jet->kill();
                break;
            case 10: {
                Coord3D pos;
                pos.zero();
                Int old_index = -7, new_index = -7;
                const Bool got = flag ? pp->calcBestParkingAssignment(id, &pos, &old_index, &new_index)
                                      : pp->calcBestParkingAssignment(id, nullptr, &old_index, &new_index);
                result = num(got ? 1 : 0) + "," + num(old_index) + "," + num(new_index) + "," + c3(pos);
                break;
            }
            case 11: result = points(pp->getTaxiLocations(id)) + "|" + points(pp->getCreationLocations(id)); break;
            case 12: pp->killAllParkedUnits(); break;
            case 13: pp->defectAllParkedUnits(flag ? w.team_b : w.team_a, 30); break;
            case 14: pp->releaseSpace(id); break;
            case 15:
            case 16: {
                // Lift the jet, or put it back, and tell whether it is a target.
                if (!jet) break;
                Coord3D p = *jet->getPosition();
                p.z = flag ? 60.0f : 0.0f;
                jet->setPosition(&p);
                if (flag) jet->setStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_AIRBORNE_TARGET));
                else jet->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_AIRBORNE_TARGET));
                break;
            }
            case 17:
            case 18: {
                // An order to the carrier, which passes it to its aircraft.
                int order = static_cast<int>(pick(6));
                // The port has no guard states yet, so aircraft are never given a
                // guard order: only an unbuilt deck, which has none, takes one.
                if (order == 0 && !(building && row <= 6)) order = 2;
                const float x = between(40.0f, 280.0f);
                const float y = between(40.0f, 280.0f);
                const Coord3D goal = at(x, y);
                op += "," + num(order) + "," + c3(goal);
                AIUpdateInterface* ai = d_obj->getAI();
                if (order == 0) ai->aiGuardPosition(&goal, GUARDMODE_NORMAL, CMD_FROM_SCRIPT);
                else if (order == 1) ai->aiAttackPosition(&goal, NO_MAX_SHOTS_LIMIT, CMD_FROM_SCRIPT);
                else if (order == 2) ai->aiAttackMoveToPosition(&goal, NO_MAX_SHOTS_LIMIT, CMD_FROM_SCRIPT);
                else if (order == 3) ai->aiIdle(CMD_FROM_SCRIPT);
                else if (order == 4) ai->aiMoveToPosition(&goal, CMD_FROM_SCRIPT);
                else if (jet) ai->aiForceAttackObject(jet, NO_MAX_SHOTS_LIMIT, CMD_FROM_SCRIPT);
                break;
            }
            case 99: field->clearStatus(MAKE_OBJECT_STATUS_MASK(OBJECT_STATUS_UNDER_CONSTRUCTION)); break;
            default: break;
            }
            // At the end of every second scene the carrier dies.
            if (row == kRows - 1 && scenario % 2 == 0) {
                d_obj->kill();
                op += ",die";
            }
            collect(jets);
            std::string jets_text;
            for (size_t n = 0; n < jets.size(); ++n) {
                Object* o = TheGameLogic->findObjectByID(jets[n]);
                std::string t = "gone";
                if (o) {
                    std::string save;
                    t = jet_delta(static_cast<int>(n), jet_text(o, &save));
                    if (t != "~" && row % 20 == 0) t += "|" + save;
                    t += "@" + num(static_cast<int>(o->getProducerID())) + "," +
                         num(o->getControllingPlayer()->getPlayerIndex()) + "," + c3(*o->getPosition());
                }
                jets_text += (n ? "~~" : "") + num(static_cast<int>(jets[n])) + "=" + t;
            }
            std::string save;
            std::string carrier = jet_delta(100, jet_text(d_obj, &save));
            if (carrier != "~" && (row < 4 || row % 15 == 0)) carrier += "|" + save;
            std::fprintf(out, ",\n{\"s\":%d,\"f\":%d,\"now\":%u,\"op\":\"%s\",\"r\":\"%s\",\"c\":\"%s\",\"j\":\"%s\",\"seed\":\"%s\"}",
                         scenario, row, static_cast<unsigned>(now), op.c_str(), result.c_str(), carrier.c_str(),
                         jets_text.c_str(), hex32(GetGameLogicRandomSeedCRC()).c_str());
        }
        (d->*access_member(DrawArrayTag()))[0] = saved;
        for (Object* o = TheGameLogic->getFirstObject(); o; o = o->getNextObject()) TheGameLogic->destroyObject(o);
        TheGameLogic->processDestroyList();
    }
    std::fprintf(out, "\n]}\n");
    std::fclose(out);
    std::rename(tmp.c_str(), path);
    std::_Exit(0);
}
