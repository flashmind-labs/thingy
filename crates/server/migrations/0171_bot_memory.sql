ALTER TABLE bots ADD COLUMN memories jsonb NOT NULL DEFAULT '{}';
ALTER TABLE crons ADD COLUMN fresh_thread boolean NOT NULL DEFAULT false;
