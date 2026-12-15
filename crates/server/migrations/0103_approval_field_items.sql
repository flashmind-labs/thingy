-- Which of the items an approval acts on a field describes, from 1, such as
-- one of several emails it moves. NULL for the card as a whole.
ALTER TABLE approval_fields ADD COLUMN item INT;
