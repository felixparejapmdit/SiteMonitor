# Paper forms and operating procedure
Proposed codes; confirm against existing forms. Reuse print framework without altering Service 5 templates. Default A4 portrait, landscape where needed, black-and-white legible, page numbers, controlled revision, unique serial, location code, date, issuer and signature lines. Allow approved paper size configuration. No mandatory QR or photo. Print preview and reprint log; voided serial never reused. Every field below must map to validated digital data or explicitly marked paper-only signature.

| Code | Form | Required fields beyond common header |
|---|---|---|
| SM-F01 | Daily Sub-Zone Inspection | occurrence, inspector, actual start/end, checklist item, OK/defect/N/A/not inspected, reason, exact location, asset, observation, F02 reference, signature |
| SM-F02 | Maintenance Concern | discovery time, reporter, location/asset, factual description, suggested priority, immediate protective action, who notified/time, related F01, reviewer |
| SM-F03 | Zone Consolidation | zone monitor, period, expected/received/missing forms, defect references, unresolved risks, endorsement, submission time |
| SM-F04 | Work Order | issue IDs, scope, priority, lead, assigned personnel, target, safety constraints, authorization, materials estimate |
| SM-F05 | Work Accomplishment | work order, each actual contributor/task/time, materials actual, deviations, results, supervisor, completion time |
| SM-F06 | Verification | work order, independent verifier, criteria, tests, pass/fail, remaining defects, follow-up, closure recommendation |
| SM-F07 | Night Incident | shift/roster, reporter, incident time, dispatch/arrival, responders, actions, external contact, mitigation, handover |
| SM-F08 | Pool Log | pool ID, readings/units, approved limits version, operator, chemical additions, retest, restriction/approval |
| SM-F09 | Elevator Log | asset ID, visual checks, abnormal signs, service provider, out-of-service status, authorized release |
| SM-F10 | Utility Log | asset ID/type, approved checklist, readings/units, alarms, actions, qualified operator |
| SM-F11 | Preventive Maintenance | plan/occurrence, checklist version, technician, tasks, readings, exceptions, next due, verification |
| SM-F12 | Daily Turnover | outgoing/incoming duty, unresolved issues/incidents, restricted areas, pending actions, responsible person, acknowledgment |

## Operating SOP (Filipino)
1. Office: i-print at i-log ang serial, zone, assigned monitor at due time. Ibigay ang form bago ang inspection; itala ang reprint o void.
2. Sub-Zone Monitor: inspeksyunin ang nakatalagang lugar; isulat ang aktuwal na oras. Markahan bawat item: Maayos, May sira, Hindi applicable (dahilan), Hindi nasuri (dahilan). Huwag hulaan ang resulta. Gumawa ng F02 para sa bawat bagong concern; tukuyin ang eksaktong lugar at asset. Kung emergency, agad tumawag sa authorized duty/security channel; huwag hintayin ang encoding.
3. Zone Monitor: tanggapin at i-check ang completeness, serial, lagda at findings. Ibalik para sa correction kung kailangan; panatilihin ang original entry at dahilan. Gumawa ng F03, ilista ang missing forms at lahat ng concern references. Pirmahan at isumite sa office sa approved cutoff.
4. Encoder: i-log ang oras ng pagtanggap; hanapin ang issued serial; i-encode ang actual inspector/reviewer at sariling account. I-validate ang entries; huwag gawing Maayos ang blank. I-link ang existing issue kung duplicate at confirmed; kung bago, gumawa ng canonical issue. I-save at i-check ang confirmation. Optional scan only if approved. I-file ang paper by date/zone/serial.
5. Maintenance Head: assess priority, assign owner, deadline and work order; communicate urgent items immediately. Track waiting reasons without resetting age.
6. Workers: fill F05 with actual individual contributions, not merely roster names. Supervisor confirms. Independent verifier completes F06; failed work returns for correction. Encode and close only after required verification.
7. Office: reconcile issued/returned/encoded/missing daily; review alerts and produce report. Late forms retain actual times and trigger report revision if necessary. Secure physical archive; access and disposal follow approved retention policy.

Cutoff, signature policy, exact inspection checklist and technical thresholds require management approval. During outages continue paper/DECT process; reconcile on restoration without duplicate records.
