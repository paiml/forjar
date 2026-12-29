//! Consolidated falsification test group 10 (22 integration test binaries -> 1).

#[path = "../release_goal_fixture/mod.rs"]
mod release_goal_fixture;

mod falsification_gate_t_judged_from;
#[cfg(feature = "container-test")]
mod falsification_image_exec;
mod falsification_lock_names_its_writer;
#[cfg(unix)]
mod falsification_no_new_function_below_grade_a;
#[cfg(unix)]
mod falsification_no_script_pipes_into_an_early_exit;
mod falsification_output_equivalence;
mod falsification_plan_body_cannot_omit_pending_work;
mod falsification_plan_discloses_its_blind_spot;
mod falsification_plan_json_discloses_its_blind_spot;
mod falsification_plan_names_its_state_dir;
mod falsification_planner_names_what_it_did_not_probe;
mod falsification_probe_answers_for_the_tree_it_was_taken_on;
mod falsification_quorum_gate_has_a_triage_shape;
mod falsification_raid_reap;
mod falsification_read_only_verbs_do_not_write;
mod falsification_release_goal_cut_books_the_tag;
mod falsification_release_goal_workflow_shape;
mod falsification_release_goals_are_measured;
mod falsification_release_object;
mod falsification_spec_generation_ownership_shape;
mod falsification_undeclared_inputs;
mod falsification_unit_exec_parity;
mod falsification_unknown_field_is_rejected_everywhere;
mod falsification_verify_cmd;
