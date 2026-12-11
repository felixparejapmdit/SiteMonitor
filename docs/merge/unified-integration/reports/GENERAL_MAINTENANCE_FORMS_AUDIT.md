# General Maintenance paper-form coverage

Reviewed 6 December 2026 (Asia/Singapore), during Phase 08. This is an audit
of the implemented records and print views against `docs/maintenance/PAPER_FORMS.md`.
It is not a claim that every proposed paper field has been implemented.

| Form | Actual record and print coverage | Serial/version controls and remaining gap |
|---|---|---|
| SM-F01 Daily Sub-Zone Inspection | Schedule, occurrence, issued form, checklist answers, actual inspection times, encoder, correction/review history; printable blank checklist | Controlled `SM-F01-YYYY-NNNNNN` counter, published checklist version, reprint/return/void/missing event history; voided numbers are never reused. This remains the full controlled paper register. |
| SM-F02 Maintenance Concern | Slip serial, discovery/reporting details, place, asset, suggested priority, immediate action, notification details, related F01, reviewer, triage/history | Entered paper serial is checked for uniqueness when present. No controlled blank-form issuance/reprint register or dedicated SM-F02 print template. |
| SM-F03 Zone Consolidation | Frozen period summary, expected/received/missing forms, concern references, unresolved risks and monitor endorsement; printable | Identified by zone/period and stored record. Not issued through the F01 serial counter. |
| SM-F04 Work Order | Scope, linked concerns, priority, zone, lead, assignees, target, safety notes and material estimate; first page of work packet | Controlled `WO-YYYY-NNNNNN` identity; preserved workflow and event history. |
| SM-F05 Work Accomplishment | Individual actual contributions/times, materials, completion results and time; second page of work packet | Uses the work-order identity. Contributions remain separate from the assignment list; completion requires recorded work/results. |
| SM-F06 Verification | Independent verifier, criteria, tests, pass/fail, remaining defects and follow-up; third page of work packet | Uses the work-order identity. A contributor/lead cannot verify their own work. |
| SM-F07 Night Incident | Duty-night/roster snapshot, occurrence/dispatch/arrival/mitigation/closure times, responders, actions, external contact and handover; printable | Incident number and optional unique entered paper serial. Corrections retain a note/history. No F01-style blank-form issuance lifecycle. |
| SM-F08 Pool Log | Equipment profile, named operator, timed numeric readings, units/approved limit version, observations, free-text chemical additions and retest link; printable equipment log | Optional entered log serial; no separate controlled issuance register. A structured pool restriction/reopening approval workflow is not implemented; do not infer authorization from a reading or a free-text observation. |
| SM-F09 Elevator Log | Equipment observations/readings, service history, breakdown/out-of-service status and named authorized return; printable equipment log | Optional entered log serial. Uses shared equipment records; no separate controlled issuance register. |
| SM-F10 Utility Log | Equipment kind/profile, readings/units/limits, observations, alarms/actions through the log/service records, named operator; printable equipment log | No versioned utility checklist definition attached to each reading. Do not describe the proposed approved checklist as implemented. |
| SM-F11 Preventive Maintenance | Plan and due occurrence, instructions, actual technician/tasks, exceptions, notes and verifier name; printable task sheet | Occurrence key prevents duplicate generation. No immutable published checklist version attached to a preventive plan/occurrence. The displayed plan instructions are not a versioned checklist. |
| SM-F12 Daily Turnover | Outgoing/incoming duty, unresolved/restricted/pending details, responsible person and open-incident IDs; printable | Phase 08 adds explicit incoming account and zone scope. Only that account acknowledges; legacy names need an office designation with reason. This is not the F01 controlled issuance register. |

## Implementation references

- `shared/src/maintenance.rs`: templates, schedules, form register, answers,
  concern details, consolidation, work, equipment and preventive records.
- `shared/src/incidents.rs`: incident, timeline and turnover records.
- `frontend/src/views/maint/mod.rs::sm_f01_html`: SM-F01 print.
- `frontend/src/views/maint/forms.rs::f03_html`: SM-F03 print.
- `frontend/src/views/maint/work.rs::work_html`: SM-F04/05/06 packet.
- `frontend/src/views/maint/assets.rs::{log_html,pm_html}`: SM-F08/09/10/11.
- `frontend/src/views/maint/incidents.rs::{f07_html,f12_html}`: SM-F07/12.
- Existing E2E specs 25–29 and 33 cover the paper chain, equipment logs,
  independent verification, incident/turnover prints and consolidation.

## Classification and legacy flow mapping

All existing native `maint_*` roots are confirmed General Maintenance; their
answers, event history, links and serial counters inherit the root's category.
Legacy recurring maintenance projects are also General. Legacy reactive
repairs in Maintenance enter category review rather than being assumed
Residential. Phase 08 records the mapping in `maintenance_classifications`;
the original records, IDs, checklist versions and serials are unchanged.

The legacy `/equipment` breakdown/return flow remains equipment health and
movement. Equipment Care adds the General maintenance profile, limits,
readings, service and preventive records around the same `assets.id`. An
existing routine project remains a `work_items.id`; it is not copied into
`maint_work_orders`. Work orders may explicitly link an existing project.
This preserves both legitimate workflows without manufacturing duplicate work.

Account zone grants remain the authorization boundary. Dated monitor
assignments determine inspection responsibility and coverage; receiving a
monitor assignment does not grant access to a zone or its records.
