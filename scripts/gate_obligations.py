"""This table lists proposed suites from the gate plan.
Only docs/production-acceptance.md determines whether a gate is met.
"""

NATIVE = "native-linux:desktop native-macos:desktop windows-shell:build windows-installer:msi windows-content:inspection"
CLEAN = "clean-linux:install clean-wsl:bootstrap clean-wsl:existing-user"
LIVE = "live-linux:live-gates-final"
BOTH = LIVE + " live-wsl:live-gates-final"
EMBEDDINGS = """
    embeddings:live_redis_and_sqlite_return_identical_ranked_hits_with_provenance
    embeddings:live_two_projects_never_share_semantic_hits
    embeddings:live_a_moved_revision_never_reads_the_old_semantic_index
    embeddings:live_changed_model_or_dimension_never_reads_the_old_index
    embeddings:live_expired_vectors_fall_back_with_the_reason
"""
PRESERVATION = """
    core:project_mcp::cleanup_keeps_untracked_work_in_a_repository_that_hides_it_from_status
    core:project_mcp::managed_worktrees_support_detached_heads_and_never_force_remove_dirty_work
    core:project_mcp::cleanup_preserves_clean_detached_commits_until_the_source_contains_them
    core:task_workflow::cancelling_a_queued_gate_prevents_later_dispatch_and_dirty_cleanup_never_forces_removal
    core:landing::test_resume_is_refused_unless_the_worktree_holds_exactly_its_commit
"""
SECTION = {
    "A": f"""
        core:ceo_wake daemon:ceo_loop daemon:edit_overlap daemon:ceo_under_load core:away_mode
        core:task_workflow browser:quests browser:away core:turn_accounting browser:turn-accounting
        core:ceo_wake::a_restart_and_two_clients_leave_one_decision_and_one_wake_for_the_question_and_each_finish
        daemon:ceo_under_load::fifty_requests_across_three_projects_stay_bounded_and_land_follow_ups_in_place
        {LIVE} script:test_live_gates
    """,
    "B": f"""
        daemon:acp_qualification core:harness_turns daemon:agent_api core:delivery_policy daemon:usage_api
        core:skills_inventory daemon:updates_api browser:sign-in browser:quest-route browser:shell
        core:harness_turns::acp_journals_every_session_update_as_a_typed_event
        daemon:acp_qualification::qualification_prompts_streams_and_cancels_permission
        {LIVE} live-linux:claude-code live-linux:codex live-linux:pi script:test_qualify_acp_local
    """,
    "C": """
        browser:artifacts browser:composer browser:shell browser:stream-replay browser:folder-drop
        browser:queue-reconnect daemon:shell_authority daemon:session_api core:harness_turns
        daemon:ceo_loop::test_upload_stores_by_digest daemon:ceo_loop::test_upload_refuses_over_project_quota
        live-linux:live-stream.browser.mjs
    """,
    "D": f"""
        lib:semantic_index::tests::provenance::sqlite_alone_returns_exact_provenance_for_every_hit
        core:context_layer::pack::the_quest_says_which_notes_were_dropped {EMBEDDINGS}
        embeddings:live_hybrid_search_keeps_semantic_hits_when_keyword_results_are_full embeddings:live_semantic_recall_at_ten_and_p90_latency
    """,
    "E": f"""
        {NATIVE} browser:design-review browser:gallery browser:features browser:command-center
        browser:owner-cards browser:whats-new browser:git browser:git-tile browser:crew
        design:reference-review native-linux:tray-restart-stop
    """,
    "G": f"""
        core:task_workflow core:delivery_policy core:landing core:delivery_operations daemon:checks_api
        browser:quests browser:merge-train herdr:slot-admission herdr:verification-receipts
        {PRESERVATION}
    """,
    "H": f"""
        {NATIVE} {CLEAN} {BOTH} signed-linux:package signed-windows:package signed-macos:notarized-prerelease
        clean-linux:recover-update-restore-clone-uninstall clean-wsl:recover-update-restore-clone-uninstall
    """,
}

GATES = {
    "A01": "daemon:ceo_loop::the_owner_hands_the_ceo_role_to_a_successor_and_keeps_the_earlier_conversation core:skills_inventory live-linux:ceo-switch",
    "A02": "core:ceo_wake::tasks_that_finish_together_are_one_wake_grouped_under_each_projects_name daemon:overlap_merge live-linux:assignment",
    "A04": "core:task_workflow::a_stage_after_two_stages_starts_from_a_merge_of_their_verified_heads core:playbooks core:workflow_graph live-linux:design-playbook",
    "A05": "core:away_switch_model core:away_mode::turning_off_saves_the_report_before_the_switch_reads_off_across_a_stop models:check-models live-linux:away",
    "A07": "core:harness_turns::takeover_intent_survives_restart_blocks_turns_and_cancels_without_launch core:session_recovery live-linux:transfer",
    "B01": "live-linux:remote-connector live-wsl:protected-settings",
    "B02": "live-linux:pre-removal live-linux:post-upgrade",
    "B03": "core:agent_branch_ratchet core:harness_turns::acp_distinguishes_rejected_resume_confirmed_cancel_and_lost_reply live-linux:pre-removal live-linux:session-continuity",
    "B04": f"{NATIVE} core:agents::accounts::a_second_account_signs_in_within_a_home_of_its_own live-wsl:accounts native-macos:test-issuer native-linux:headless-issuer",
    "B05": "core:delivery_policy::routes_on_fresh_model_specific_allowance_and_fails_closed live-linux:allowance-routing",
    "B08": f"{CLEAN} core:harness_turns::acp_confirms_model_and_effort_before_new_and_resumed_prompts live-linux:model-effort",
    "B09": "daemon:session_api::agui_permission_interrupt_ends_the_run_and_a_reconnect_waits_for_the_answer live-linux:permissions",
    "B10": "core:harness_turns::full_access_is_bound_to_one_chat_instance_and_folder_until_it_ends macos-sandbox:macos_modes clean-wsl:containment",
    "C01": "daemon:session_api::agui_reconnect_resumes_after_last_event_id_and_replays_no_row live-linux:reconcile",
    "C02": "browser:artifacts",
    "C04": "live-linux:tool-activity",
    "C05": f"{NATIVE} core:harness_turns::test_turn_carries_image_block clean-wsl:folder-drop live-linux:image-challenge",
    "C07": "daemon:session_api::message_queue_persists_edits_and_dispatches_once live-linux:steer",
    "C08": "native-macos:shell-authority clean-wsl:shell-authority",
    "D02": "embeddings:live_redis_and_sqlite_return_identical_ranked_hits_with_provenance",
    "D04": "lib:semantic_index::tests::qualification::first_measurement_is_preserved_and_regressions_fail embeddings:model-identity",
    "D05": EMBEDDINGS,
    "D07": "core:context_cache_boundary core:harness_turns::a_session_keeps_when_its_agent_last_compacted_and_not_a_compaction_that_failed lib:orchestration::tests::current_history_and_scope_survive_restart live-linux:compaction",
    "E01": "script:test_desktop_lifecycle_check native-macos:desktop-smoke clean-wsl:desktop-lifecycle",
    "E02": "browser:tiles browser:crew",
    "E03": "design:findings-and-waivers",
    "E05": "browser:git browser:git-tile native-linux:inline-review",
    "E07": "core:browser_sites::the_tab_reloads_after_a_landed_edit core:browser_sites browser:browser-sites browser:landed-preview live-linux:preview",
    "E09": "browser:artifacts live-linux:generated-artifacts",
    "E10": "browser:shell design:wall-contrast",
    "E11": f"{CLEAN} {BOTH} daemon:setup_boundaries browser:setup-journey browser:settings",
    "F05": PRESERVATION,
    "G01": "core:delivery_contract herdr:delivery-contract",
    "G02": "herdr:slot-admission",
    "G04": "core:tier_journey core:task_workflow::repair_budget_is_durable_and_caps_three_code_changes_across_repeated_failures core:task_workflow::a_reviewer_on_the_implementers_harness_and_model_is_refused_at_creation",
    "G05": "herdr:verification-receipts",
    "G06": "core:delivery_operations::rejected_push_is_a_definite_failure_naming_the_branch core:delivery_operations::test_owner_decision_is_void_after_a_new_commit",
    "G09": "daemon:storage_api browser:gallery browser:settings",
    "H05": "script:test_release_manifest script:test_signing_identity script:test_check_linux_package",
    "H06": "script:test_clean_install daemon:setup_machine core:project_mcp clean-linux:connectors clean-wsl:connectors",
    "H07": "script:test_installed_update script:test_update_manifest daemon:updates_api update:lib browser:settings clean-linux:rollback clean-wsl:rollback",
    "H08": "core:state_backup core:state_isolation core:safe_uninstall lib:archive::tests::archive_steps_are_equal_behind_100_and_5000_tasks script:test_state_snapshot script:test_uninstall_journey",
    "H11": "browser:shell browser:owner-cards browser:quests design:readme-captures clean-linux:screenshot-digests",
    "H12": "script:test_publication publication:verify-publication",
}

NATIVE_WORKFLOW = "Native desktop candidate qualification"
HOSTED_JOBS = {
    "herdr": ("V2 release validation", "linux-candidate"),
    "embeddings": ("V2 release validation", "linux-candidate"),
    "models": ("V2 source qualification", "models"),
    "macos-sandbox": ("V2 source qualification", "macos-sandbox"),
    "native-linux": (NATIVE_WORKFLOW, "desktop (ubuntu-24.04, deb)"),
    "native-macos": (NATIVE_WORKFLOW, "desktop (macos-15, dmg)"),
    "windows-shell": (NATIVE_WORKFLOW, "Windows shell build and recorded-output tests (no WSL2, no installer)"),
    "windows-installer": (NATIVE_WORKFLOW, "Windows MSI build, unsigned, for the installer content check"),
    "windows-content": (NATIVE_WORKFLOW, "Check the Windows MSI holds exactly the expected content"),
    "signed-linux": ("Release", "Build the Linux package"),
    "signed-windows": ("Release", "Sign the Windows installer"),
    "signed-macos": ("Release", "Sign, notarise and staple the macOS app and disk image"),
}

RECORDED = {"C02", "D02", "D05", "G02", "G05"}
OBLIGATIONS = {
    gate: set(tests.split()) | (set() if gate in RECORDED else set(SECTION.get(gate[0], "").split()))
    for gate, tests in GATES.items()
}
