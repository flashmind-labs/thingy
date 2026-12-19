-- Providers that leaked raw tool-call markup into a model's reply: the
-- server routes that model around them until someone removes the row.
-- `model` is the OpenRouter id, such as `vendor/model`.
CREATE TABLE learned_provider_ignores (
    model TEXT NOT NULL,
    provider TEXT NOT NULL,
    learned_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (model, provider)
);
