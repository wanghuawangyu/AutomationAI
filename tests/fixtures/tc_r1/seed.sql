-- TC-R1 运行历史数据集（11 条 job_runs + 11 条 step_records；时间戳相对注入时刻）
-- 注入：python -c 或者测试代码 sqlite3 执行本文件；waiting 行 started_at_ms 为 NULL
INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r01','seed-job-01','virtual',NULL,'single_op','op','op-1',2,'check_tests','check_tests','{}','/path/ws-001','success',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000 + 5000,5000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000 + 5000);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s01','r01','step-01',1,1,'opx-1',2,'check_tests',NULL,'job','success','{}','body-check_tests','/path/ws-000',NULL,'output success',0,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 600000 + 5000,5000);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r02','seed-job-02','virtual',NULL,'single_workflow','workflow','wf-1',2,'deploy_workflow','deploy_workflow','{}','/path/ws-002','failed','error',(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000 + 8200,8200,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000 + 8200);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s02','r02','step-02',1,1,'wfx-1',2,'deploy_workflow',NULL,'job','failed','{}','body-deploy_workflow','/path/ws-000',NULL,'output failed',1,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 1800000 + 8200,8200);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r03','seed-job-03','persistent',1,'schedule','workflow','wf-1',1,'hourly_check','hourly_check','{}','/path/ws-003','success',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000 + 5300,5300,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000 + 5300);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s03','r03','step-03',1,1,'wfx-1',1,'hourly_check',NULL,'job','success','{}','body-hourly_check','/path/ws-000',NULL,'output success',0,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 7200000 + 5300,5300);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r04','seed-job-04','persistent',2,'schedule','op','op-1',2,'clean_logs','daily_cleanup','{}','/path/ws-001','success',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000 + 3200,3200,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000 + 3200);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s04','r04','step-04',1,1,'opx-1',2,'clean_logs',NULL,'job','success','{}','body-clean_logs','/path/ws-000',NULL,'output success',0,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 10800000 + 3200,3200);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r05','seed-job-05','persistent',3,'schedule','op','op-1',3,'process_data','data_sync','{}','/path/ws-002','failed','error',(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000 + 4100,4100,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000 + 4100);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s05','r05','step-05',1,1,'opx-1',3,'process_data',NULL,'job','failed','{}','body-process_data','/path/ws-000',NULL,'output failed',1,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 21600000 + 4100,4100);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r06','seed-job-06','persistent',2,'manual','workflow','wf-1',2,'deploy_workflow','deploy_workflow','{}','/path/ws-004','timeout','timeout',(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000 + 120000,120000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000 + 120000);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s06','r06','step-06',1,1,'wfx-1',2,'deploy_workflow',NULL,'job','timeout','{}','body-deploy_workflow','/path/ws-000',NULL,'output timeout',NULL,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 72000000 + 120000,120000);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r07','seed-job-07','virtual',NULL,'single_op','op','op-1',2,'review','review','{}','/path/ws-001','success',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000 + 6100,6100,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000 + 6100);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s07','r07','step-07',1,1,'opx-1',2,'review',NULL,'job','success','{}','body-review','/path/ws-000',NULL,'output success',0,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 144000000 + 6100,6100);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r08','seed-job-08','persistent',1,'retry','workflow','wf-1',1,'hourly_check','hourly_check','{}','/path/ws-003','cancelled','cancelled',(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000 + 1500,1500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000 + 1500);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s08','r08','step-08',1,1,'wfx-1',1,'hourly_check',NULL,'job','cancelled','{}','body-hourly_check','/path/ws-000',NULL,'output cancelled',NULL,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 180000000 + 1500,1500);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r09','seed-job-09','persistent',2,'manual','op','op-1',2,'notify','notify','{}','/path/ws-004','running',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 300000,NULL,NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 300000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 300000 + 0);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s09','r09','step-09',1,1,'opx-1',2,'notify',NULL,'job','running','{}','body-notify','/path/ws-000',NULL,'output running',NULL,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 300000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 300000,NULL,NULL);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r10','seed-job-10','persistent',1,'schedule','workflow','wf-1',1,'log_analysis','log_analysis','{}','/path/ws-005','waiting',NULL,NULL,NULL,NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 0 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 0 + 0);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s10','r10','step-10',1,1,'wfx-1',1,'log_analysis',NULL,'job','waiting','{}','body-log_analysis','/path/ws-000',NULL,'output waiting',NULL,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 0 - 500,NULL,NULL,NULL);

INSERT INTO job_runs(run_id,job_id,job_kind,job_version,triggered_by,target_kind,target_id,target_version,target_name,name,inputs,workspace,status,terminated_by,started_at_ms,finished_at_ms,duration_ms,created_at_ms,updated_at_ms)
VALUES('r11','seed-job-11','persistent',1,'manual','op','op-1',1,'clean_logs','clean_logs','{}','/path/ws-005','success',NULL,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000 + 3100,3100,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000 - 1000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000 + 3100);

INSERT INTO step_records(record_id,run_id,step_id,activation_seq,retry_seq,op_id,op_version,op_name,client_id,source,status,inputs,body_snapshot,workspace,outputs,raw_output,exit_code,error,timeout_ms,timed_out,created_at_ms,started_at_ms,finished_at_ms,duration_ms)
VALUES('s11','r11','step-11',1,1,'opx-1',1,'clean_logs',NULL,'job','success','{}','body-clean_logs','/path/ws-000',NULL,'output success',0,NULL,60000,0,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000 - 500,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000,(CAST(strftime('%s','now') AS INTEGER) * 1000) - 345600000 + 3100,3100);

