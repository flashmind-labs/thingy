"""Measures each embedding model's cosines on labelled memory pairs and maps
the text-embedding-3-small cuts onto them, for the per-model thresholds in
crates/server/src/memory/memories/embeddings.rs.

Usage: OPENROUTER_API_KEY=... python3 scripts/embedding_thresholds.py
"""

import json
import math
import os
import statistics
import urllib.request
from pathlib import Path

PAIRS = Path(__file__).parent.parent / "crates/server/src/tests/embedding_pairs.json"
REFERENCE = "openai/text-embedding-3-small"
MODELS = [
    REFERENCE,
    "openai/text-embedding-3-large",
    "google/gemini-embedding-2",
    "cohere/embed-5-pro",
    "qwen/qwen3-embedding-8b",
    "mongodb/voyage-4-large",
]
# Cosines of the text-embedding-3-small cuts that are compared memory to memory.
REFERENCE_CUTS = {"duplicate": 0.880, "near": 0.748, "related": 0.600, "recallable": 0.220}


def embed(model, texts, key):
    # One text per call: with zero data retention on, OpenRouter refuses
    # batches for some models, gemini-embedding-2 among them.
    return [embed_one(model, text, key) for text in texts]


def embed_one(model, text, key):
    body = json.dumps({"model": model, "input": text}).encode()
    request = urllib.request.Request(
        "https://openrouter.ai/api/v1/embeddings",
        data=body,
        headers={"Authorization": f"Bearer {key}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request) as reply:
        data = json.load(reply)["data"]
    return data[0]["embedding"]


def cosine(a, b):
    dot = sum(x * y for x, y in zip(a, b))
    return dot / (math.sqrt(sum(x * x for x in a)) * math.sqrt(sum(y * y for y in b)))


def main():
    key = os.environ["OPENROUTER_API_KEY"]
    pairs = json.loads(PAIRS.read_text())["pairs"]
    texts = sorted({text for _, a, b in pairs for text in (a, b)})
    scores = {}

    for model in MODELS:
        try:
            vectors = dict(zip(texts, embed(model, texts, key)))
        except Exception as error:  # noqa: BLE001
            print(f"{model}: {error}")
            continue
        norms = [math.sqrt(sum(x * x for x in v)) for v in vectors.values()]
        scores[model] = [cosine(vectors[a], vectors[b]) for _, a, b in pairs]
        by_label = {}
        for (label, _, _), score in zip(pairs, scores[model]):
            by_label.setdefault(label, []).append(score)
        medians = {label: round(statistics.median(v), 3) for label, v in by_label.items()}
        print(f"{model}: norm {min(norms):.4f}..{max(norms):.4f} medians {medians}")

    reference = scores[REFERENCE]
    for model, model_scores in scores.items():
        slope, intercept = statistics.linear_regression(reference, model_scores)
        cuts = {name: round(intercept + slope * cut, 3) for name, cut in REFERENCE_CUTS.items()}
        print(f"{model}: {cuts}")


main()
