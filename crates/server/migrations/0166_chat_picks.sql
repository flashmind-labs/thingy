-- The model and thinking level a member picked for the chat, as the apps name
-- them. NULL follows Settings.
ALTER TABLE chat_members ADD COLUMN model_pick TEXT;
ALTER TABLE chat_members ADD COLUMN thinking_pick TEXT;
