-- Turns keep every level a chat may think at, as `ReasoningLevel` names them.
ALTER TYPE reasoning_level ADD VALUE IF NOT EXISTS 'minimal' BEFORE 'low';
ALTER TYPE reasoning_level ADD VALUE IF NOT EXISTS 'xhigh' AFTER 'high';
ALTER TYPE reasoning_level ADD VALUE IF NOT EXISTS 'max' AFTER 'xhigh';
