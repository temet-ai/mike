-- Fixture for test_sources.py on a new clone of the local test template.
INSERT INTO projects.projects (project_path,display_name) VALUES ('test/reader','sample') RETURNING id AS pid \gset
INSERT INTO sessions.sessions (project_id,session_uuid,kind)
VALUES (:pid,gen_random_uuid(),'interactive') RETURNING id AS sid \gset
INSERT INTO sessions.sessions (project_id,session_uuid,kind)
VALUES (:pid,gen_random_uuid(),'interactive') RETURNING id AS review_sid \gset
INSERT INTO requests.requests(session_id,project_id,method_id,path,is_streaming,message_count,is_tool_loop,
    status_id,params,last_user_message,human_prompt,turn_type_id,turn_origin_id,created_at)
SELECT CASE WHEN body LIKE 'blind check%' THEN :review_sid ELSE :sid END,
    :pid,(SELECT min(id) FROM requests.methods),'/test',false,1,false,
    (SELECT id FROM requests.statuses WHERE code = 'complete'),'{}',body,body,
    (SELECT min(id) FROM requests.turn_types),(SELECT id FROM requests.turn_origins WHERE code='primary'),at
FROM (VALUES ('déjà / "test"', '2024-12-20'::timestamptz),('do it', '2025-01-01'),('thanks', '2025-01-05'),
             ('blind check 1: accepted', '2025-01-08'),('blind check 2: no', '2025-01-08')) m(body,at)
ORDER BY at;
INSERT INTO memory.operator_turns(session_id,project_id,start_request_id,end_request_id,opened_by,
    created_at,user_prompt,final_assistant_text,closed_at,tool_call_count)
SELECT session_id,:pid,id,id,'operator',created_at,human_prompt,'result',created_at + interval '3 days',1
FROM requests.requests WHERE project_id=:pid ORDER BY id;
UPDATE requests.requests q SET operator_turn_id=t.id FROM memory.operator_turns t WHERE q.id=t.start_request_id;
SELECT id AS tid,start_request_id AS rid FROM memory.operator_turns WHERE user_prompt='do it' \gset
SELECT start_request_id AS earlier FROM memory.operator_turns WHERE user_prompt LIKE 'déjà%' \gset
SELECT id AS ntid,start_request_id AS nrid FROM memory.operator_turns WHERE user_prompt='thanks' \gset
SELECT id AS reviewed FROM memory.operator_turns WHERE user_prompt='blind check 1: accepted' \gset
SELECT id AS reviewed2 FROM memory.operator_turns WHERE user_prompt='blind check 2: no' \gset
INSERT INTO memory.turn_facts(operator_turn_id,session_id,builder_version,built_at,max_request_id,prompt_kind,
    prompt_kind_at_close,next_state,next_state_at_close,text_chars,text_cut_at,aborted,interrupted,
    close_cause,ended_on,ended_on_version,next_genuine_request_id,next_genuine_turn_id,next_genuine_at)
SELECT id,session_id,'test',now(),start_request_id,'genuine','genuine','resolved','pending',6,6,false,false,
    'idle_reap','report','test',:nrid,:ntid,'2025-01-05'
FROM memory.operator_turns WHERE project_id=:pid;
INSERT INTO memory.reply_links(message_id,session_id,later_turn_id,read_as,is_quoted,read_at)
VALUES (:nrid,:sid,:tid,'the_later_exchange',false,'2025-01-05');
INSERT INTO responses.responses(request_id,response_status,stop_reason_id,completed_at)
VALUES (:rid,200,(SELECT id FROM responses.stop_reasons WHERE code='end_turn'),'2025-01-04'),
       (:earlier,200,(SELECT id FROM responses.stop_reasons WHERE code='end_turn'),'2024-12-23');
INSERT INTO responses.stream_blocks(request_id,session_id,block_type_id,seq_ord,content,content_sha256,byte_size)
VALUES (:rid,:sid,(SELECT id FROM responses.stream_block_types WHERE code='text'),0,'result',encode(sha256('result'),'hex'),6),
       (:earlier,:sid,(SELECT id FROM responses.stream_block_types WHERE code='text'),0,'before',encode(sha256('before'),'hex'),6);
INSERT INTO tools.uses(wire_tool_use_id,request_id,ord,tool_name,input,session_id,created_at)
VALUES ('test-command',:rid,0,'Bash','{"command":"cargo check"}',:sid,'2025-01-03') RETURNING id AS tool \gset
INSERT INTO tools.results(request_id,tool_use_id,ord,is_error,content,content_sha256,content_bytes,session_id,created_at)
VALUES (:rid,:tool,0,false,to_jsonb('passed'::text),encode(sha256('passed'),'hex'),6,:sid,'2025-01-03');
INSERT INTO memory.lessons(project_id,kind_id,text)
VALUES (:pid,1,'run checks') RETURNING id AS lid \gset
INSERT INTO memory.supplied_items(session_id,request_id,item_kind,route,item_text,lesson_id,supplied_at,lesson_revision)
VALUES (:sid,:rid,'lesson','tether','run checks',:lid,'2025-01-02',1) RETURNING id AS item \gset
INSERT INTO decisions.lesson_receipts(supplied_item_id,revision,verdict,available_at,writer,source,source_key,
    exposed_at,applicable,both_ways,followed)
VALUES (:item,1,'used','2025-01-05','session','lesson_action_v1','tool:'||:tool,'2025-01-01',true,true,true);
INSERT INTO decisions.opportunities(id,point,variant,subject_key,group_key,eligibility,session_id,
    first_asked_at,known_until)
VALUES(gen_random_uuid(),'turn_judge','turn_judge_v5','turn:'||:tid,'session:'||:sid,'eligible',:sid,
       '2025-01-06','2025-01-06') RETURNING id AS op \gset
INSERT INTO decisions.items(opportunity_id,question_key,axis,item_key,position,target_type)
VALUES (:'op','reaction','reaction','turn:'||:tid,0,'choice') RETURNING id AS item2 \gset
INSERT INTO decisions.snapshots(opportunity_id,state_hash,state)
VALUES (:'op','abc','{"operator_request":"do it","assistant_turn_end":"result","operator_next_message":"thanks",
        "earlier_request":"déjà / \"test\"","answer_before_the_request":"before"}');
INSERT INTO decisions.opportunities(id,point,variant,subject_key,group_key,eligibility,session_id,
    operator_turn_id,request_id,first_asked_at,known_until)
VALUES(gen_random_uuid(),'correction_classifier','correction_classifier_v3','request:'||:nrid||'/turn:'||:tid,
       'session:'||:sid,'eligible',:sid,:tid,:nrid,'2025-01-06','2025-01-06') RETURNING id AS op2 \gset
INSERT INTO decisions.items(opportunity_id,question_key,axis,item_key,position,target_type)
VALUES (:'op2','corrects_prior_turn','corrects_prior_turn','request:'||:nrid||'/turn:'||:tid,0,'yes_no')
RETURNING id AS item3 \gset
INSERT INTO decisions.snapshots(opportunity_id,state_hash,state)
SELECT :'op2','def',state FROM decisions.snapshots WHERE opportunity_id=:'op';
INSERT INTO decisions.blind_checks(item_id,session_id,offered,stratum,chance,is_uniform,drawn_at,opened_at,
    said_at,answered_at,answer,proof)
VALUES(:item2,:review_sid,'[{"answer":"accepted","value":"accepted"},{"answer":"unsure","value":"unsure"}]',
       'uncertain',0.2,true,'2025-01-07','2025-01-07','2025-01-08','2025-01-08','accepted','check:1/turn:'||:reviewed),
      (:item3,:review_sid,'[{"answer":"yes","value":"true"},{"answer":"no","value":"false"}]',
       'uncertain',0.2,true,'2025-01-07','2025-01-07','2025-01-08','2025-01-08','false','check:2/turn:'||:reviewed2);
INSERT INTO decisions.evidence(point,axis,item_key,state,value,writer,source,source_version,source_key,
    observed_at,available_at,stated_at,detail)
VALUES ('turn_judge','check_happened','turn:'||:tid,'settled','true','code','turn_receipts_v1',1,'turn:'||:tid,
        '2025-01-04','2025-01-04','2025-01-04',jsonb_build_object('tool_uses',jsonb_build_array(:tool),
        'dialogue_digest', encode(sha256(convert_to(
           '{"answer_before_the_request":"before","assistant_turn_end":"result","earlier_request":"déjà / \"test\"","operator_request":"do it"}',
           'UTF8')), 'hex')));
INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,
    decided_at,available_at,features,target,writer,source,source_key,revision,ask_digest,origins)
VALUES ('lesson_supply','lesson_selection_v1','applicable','supplied_item:'||:item,'session:'||:sid,:sid,
        '2025-01-02','2025-01-05','{}','true','session','lesson_receipt','tool:'||:tool,1,NULL,
        jsonb_build_array(decisions.learning_origin('lesson', :lid::text))),
       ('turn_judge','turn_judge_v5','reaction','turn:'||:tid,'session:'||:sid,:sid,
        '2025-01-06','2025-01-08','{}','accepted','operator','blind_check','blind_check:1',1,NULL,
        '[{"kind":"blind_check","id":"1"}]'),
       ('turn_judge','turn_judge_stop_v1','check_happened','turn:'||:tid,'session:'||:sid,:sid,
        '2025-01-04','2025-01-04','{}','true','code','turn_receipts_v1','turn:'||:tid||'/check_happened',1,repeat('d',64),
        jsonb_build_array(jsonb_build_object('kind','judged_turn','id',:tid::text))),
       ('supply_verdict','supply_verdict_v6','situation_met','supplied_item:'||:item,'session:'||:sid,:sid,
        '2025-01-04','2025-01-05','{}','true','session','lesson_applied','tool:'||:tool,1,repeat('e',64),
        jsonb_build_array(jsonb_build_object('kind','turn','id',:tid::text))),
       ('correction_classifier','correction_classifier_v3','corrects_prior_turn',
        'request:'||:nrid||'/turn:'||:tid,'session:'||:sid,:sid,
        '2025-01-06','2025-01-08','{}','false','operator','blind_check','blind_check:2',1,NULL,
        '[{"kind":"blind_check","id":"2"}]');
-- The same turn, whose receipts left the shipment open. Two rules read its calls and a session
-- noted the answer. The judge was asked about it a day after the turn ended.
INSERT INTO decisions.opportunities(id,point,variant,subject_key,group_key,eligibility,session_id,
    operator_turn_id,first_asked_at,known_until)
VALUES(gen_random_uuid(),'turn_judge','turn_judge_stop_v1','turn:'||:tid,'session:'||:sid,'eligible',:sid,:tid,
       '2025-01-05','2025-01-05') RETURNING id AS op3 \gset
INSERT INTO decisions.items(opportunity_id,question_key,axis,item_key,position,target_type)
VALUES (:'op3','shipment_happened','shipment_happened','turn:'||:tid,0,'yes_no') RETURNING id AS item4 \gset
INSERT INTO decisions.evidence(point,axis,item_key,state,value,writer,source,source_version,source_key,partial,
    observed_at,available_at,stated_at,detail)
SELECT 'turn_judge','shipment_happened',item_key,'unknown',NULL,'code',source,1,source_key,false,
       observed_at,available_at,stated_at,detail || '{"tool_uses":[],"why_unknown":"test"}'
FROM decisions.evidence WHERE source='turn_receipts_v1';
INSERT INTO decisions.evidence(point,axis,item_key,state,value,writer,source,source_version,source_key,partial,
    observed_at,available_at,stated_at,detail)
SELECT 'turn_judge','shipment_happened','turn:'||:tid,'settled','true','code',source,1,'turn:'||:tid,true,
       '2025-01-04','2025-01-04','2025-01-04',jsonb_build_object('tool_uses',jsonb_build_array(:tool))
FROM unnest(ARRAY['turn_outcomes_v1','turn_outcomes_read_v1']) source;
INSERT INTO workspace.session_notes(session_id,kind,title,status,tags,created_at,updated_at)
VALUES (:review_sid,'decision_observations','private note title','done','{decision-evidence}','2025-01-07','2025-01-07')
RETURNING id AS note \gset
INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,
    decided_at,available_at,features,target,writer,source,source_key,revision,ask_digest,origins)
SELECT 'turn_judge','turn_judge_stop_v1','shipment_happened','turn:'||:tid,'session:'||:sid,:sid,
       at,at,'{}','true','code',source,'turn:'||:tid||'/shipment_happened',1,repeat('f',64),
       jsonb_build_array(jsonb_build_object('kind','judged_turn','id',:tid::text))
FROM (VALUES ('turn_outcomes_v1','2025-01-05'::timestamptz),('turn_outcomes_read_v1','2025-01-04')) v(source,at)
ORDER BY at DESC;
INSERT INTO decisions.learning_examples(point,variant,axis,item_key,group_key,session_id,
    decided_at,available_at,features,target,writer,source,source_key,revision,ask_digest,origins)
VALUES ('turn_judge','turn_judge_stop_v1','shipment_happened','turn:'||:tid,'session:'||:sid,:sid,
        '2025-01-05','2025-01-07','{}','true','session','session_observation_v1','item:'||:item4,1,NULL,
        jsonb_build_array(decisions.learning_origin('session_note', :note::text),
                          decisions.learning_origin('turn_answer', :tid::text)));
INSERT INTO decisions.learning_texts(example_id,ask,expires_at)
SELECT id, '{"state":{"operator_prompt":"do it","final_reply":"result","memory":{"text":"run checks"}}}'::jsonb,
        now() + interval '1 day'
FROM decisions.learning_examples WHERE source = 'lesson_applied';
INSERT INTO decisions.learning_runs(point,variant,axis,manifest_digest,train_ids,calibration_ids,test_ids,
    reserved_ids,windows,counts,policy,decision,reason,code_version,started_at)
SELECT point,variant,axis,repeat('a',64),ARRAY[id],'{}','{}','{}',
    '{"from":"2025-01-01T00:00:00Z","calibration_from":"2025-01-14T00:00:00Z",
      "test_from":"2025-01-22T00:00:00Z","to":"2025-01-31T00:00:00Z"}',
    '{}','{"min_class_examples":5,"min_test_groups":10}','insufficient','test','test',now()
FROM decisions.learning_examples ORDER BY id;
INSERT INTO eval.import_batches(source_key,manifest,counts,imported_by) VALUES ('test','{}','{}','test');
-- A withdrawn exclusion must not invalidate any of the five baselines.
INSERT INTO eval.population_exclusions(session_id,reason,import_batch_id,withdrawn_at)
VALUES (:sid,'scratch_project',1,now());
