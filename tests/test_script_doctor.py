"""Two-speaker scripts, the Script Doctor and translation — with fake LLMs, no network."""

import pytest

from purffle_shorts.config import Settings
from purffle_shorts.script import (
    Script,
    build_prompt,
    lint_script,
    normalize,
    offline_script,
    review_script,
    rubric_score,
    scene_count_bounds,
    scene_plan,
    script_from_data,
    translate_script,
)


class FakeLLM:
    label = "fake:model"

    def __init__(self, reply=None, error=None):
        self.reply, self.error, self.calls = reply, error, []

    def complete_json(self, system, user, schema=None, max_tokens=4000, temperature=None):
        self.calls.append({"system": system, "user": user, "schema": schema, "temperature": temperature})
        if self.error:
            raise self.error
        return self.reply(user) if callable(self.reply) else self.reply


def _scenes(n, words=8, speakers="A"):
    return [{"speaker": speakers[i % len(speakers)], "narration": " ".join(["word"] * words) + ".",
             "search_query": f"q{i}", "image_prompt": f"p{i}"} for i in range(n)]


def test_dialogue_keeps_speakers_and_fills_cast():
    s = normalize({"title": "T", "cast": ["Mia"], "scenes": _scenes(4, speakers="AB")}, "x", "dialogue", "en")
    assert [sc.speaker for sc in s.scenes] == ["A", "B", "A", "B"]
    assert s.cast == ["Mia", "Sam"] and s.multi_speaker
    assert s.speaker_name("B") == "Sam"


def test_single_narrator_formats_ignore_speakers():
    s = normalize({"title": "T", "cast": ["X", "Y"], "scenes": _scenes(4, speakers="AB")}, "x", "facts", "en")
    assert {sc.speaker for sc in s.scenes} == {"A"} and s.cast == [] and not s.multi_speaker


def test_chat_allows_more_scenes_and_merges_only_same_speaker():
    s = normalize({"scenes": _scenes(26, words=2, speakers="AB")}, "x", "chat", "en")
    assert len(s.scenes) == 26  # alternating speakers can't be merged
    s = normalize({"scenes": _scenes(26, words=2, speakers="A")}, "x", "chat", "en")
    assert len(s.scenes) == 20


def test_from_dict_ignores_unknown_and_missing_fields():
    d = offline_script("", Settings()).to_dict()
    d["future_field"] = 1
    d["scenes"][0]["extra"] = "x"
    del d["cast"]
    s = Script.from_dict(d)
    assert s.title and s.cast == [] and s.scenes[0].speaker == "A"


def test_script_from_data_detects_a_conversation():
    s = script_from_data({"title": "Chat", "scenes": _scenes(4, speakers="AB")}, Settings())
    assert s.style == "dialogue" and s.multi_speaker


def test_scene_plan_by_format():
    assert scene_plan("facts", 40) == (114, 11)
    assert scene_plan("chat", 40)[1] == 14
    assert scene_plan("dialogue", 40)[1] == 11
    assert scene_count_bounds("facts", 40) == (9, 14)
    assert scene_count_bounds("story", 60) == (14, 16)
    assert scene_count_bounds("facts", 10) == (3, 6)


def test_prompt_requires_enough_distinct_scene_boxes_without_cutting_narration():
    _, user = build_prompt("a lost dog", "story", Settings(target_seconds=40), [])
    assert "do NOT compress the entire script into 3–5 oversized scene boxes" in user
    assert "divide it across more scenes instead of cutting text" in user
    assert "acceptable range is 9–14" in user


def test_prompt_carries_format_rules_and_channel_insights():
    _, user = build_prompt("cats", "chat", Settings(), [], insights="What performed best: X")
    assert "text message" in user and '"Me"' in user and "What performed best: X" in user
    _, user = build_prompt("cats", "facts", Settings(), [])
    assert 'speaker is always "A"' in user


def _draft(words=10, n=4):
    return normalize({"title": "Draft", "hook_text": "HOOK", "scenes": _scenes(n, words)}, "cats", "facts", "en")


def test_doctor_rewrite_is_used_when_sane():
    settings = Settings(target_seconds=16)  # 41-word target
    better = {"title": "Better", "hook_text": "WOW", "cast": [], "scenes": _scenes(5, 9), "description": "d",
              "hashtags": ["#cats"], "tags": ["cats"], "category": "pets"}
    llm = FakeLLM({"score": 91, "issues": ["Weak hook", "Scene 3 is vague"], "script": better})
    out = review_script(llm, _draft(), settings)
    assert out.title == "Better" and out.score == 91 and out.review[0] == "Weak hook"
    assert out.category == "pets" and out.style == "facts"
    assert llm.calls[0]["schema"]["required"] == ["rubric", "issues", "script"]
    assert all(c["temperature"] == 0.2 for c in llm.calls)  # grading is repeatable


def test_doctor_rewrite_with_wrong_length_is_ignored():
    llm = FakeLLM({"score": 40, "issues": ["too long"], "script": {"title": "Bloated", "scenes": _scenes(30, 20)}})
    out = review_script(llm, _draft(), Settings(target_seconds=16))
    assert out.title == "Draft" and out.score == 40


def test_doctor_failure_never_fails_the_video():
    draft = _draft()
    assert review_script(FakeLLM(error=RuntimeError("503")), draft, Settings()) is draft
    assert draft.score is None


def test_doctor_score_only_and_off():
    llm = FakeLLM({"score": "77", "issues": []})
    out = review_script(llm, _draft(), Settings(script_review="score"))
    assert out.title == "Draft" and out.score == 77 and "script" not in llm.calls[0]["schema"]["properties"]
    off = FakeLLM({"score": 1})
    review_script(off, _draft(), Settings(script_review="off"))
    assert off.calls == []


def test_score_mode_uses_one_model_call_for_story_scripts():
    draft = normalize({
        "title": "A strange discovery",
        "scenes": [
            {"narration": "A strange sound came from the locked room.", "search_query": "locked room",
             "image_prompt": "A locked room in an old house, cinematic wide shot."},
            {"narration": "The old pipes were expanding in the cold.", "search_query": "old heating pipes",
             "image_prompt": "Old metal heating pipes expanding, close-up."},
        ],
    }, "mystery", "story", "en")
    llm = FakeLLM({"rubric": RUBRIC_LOW, "issues": ["Weak payoff"]})
    out = review_script(llm, draft, Settings(script_review="score"))
    assert out.score == rubric_score(RUBRIC_LOW)
    assert len(llm.calls) == 1

def test_translation_keeps_footage_and_speakers():
    src = normalize({"title": "Hi", "cast": ["A1", "B1"], "scenes": _scenes(4, speakers="AB")}, "x", "dialogue", "en")

    def reply(user):
        assert "Spanish" in user and "EXACTLY 4 scenes" in user
        return {"title": "Hola", "hook_text": "HOLA", "cast": ["Ana", "Bea"], "category": "education",
                "scenes": [{"speaker": "A", "narration": f"frase {i}.", "search_query": "cambiado",
                            "image_prompt": "cambiado"} for i in range(4)],
                "description": "d", "hashtags": ["#hola"], "tags": ["hola"]}
    out = translate_script(FakeLLM(reply), src, "es")
    assert out.language == "es" and out.title == "Hola" and out.cast == ["Ana", "Bea"]
    assert [s.search_query for s in out.scenes] == ["q0", "q1", "q2", "q3"]
    assert [s.speaker for s in out.scenes] == ["A", "B", "A", "B"]


def test_translation_with_wrong_scene_count_is_rejected():
    src = _draft(n=4)
    with pytest.raises(ValueError, match="scenes"):
        translate_script(FakeLLM({"title": "x", "scenes": _scenes(3)}), src, "fr")


@pytest.mark.parametrize("style", ["dialogue", "chat"])
def test_offline_conversations_are_complete(style):
    s = offline_script("", Settings(), style)
    assert s.style == style and s.multi_speaker and len(s.cast) == 2 and len(s.scenes) >= 8


def test_reddit_story_is_one_narrator_with_handles():
    data = {"title": "t", "cast": ["pettyrevenge", "quiet otter"], "scenes": _scenes(6, speakers="AB")}
    s = normalize(data, "x", "reddit", "en")
    assert s.cast == ["r/pettyrevenge", "u/quiet_otter"]
    assert {sc.speaker for sc in s.scenes} == {"A"} and not s.multi_speaker
    assert normalize({"title": "t", "scenes": _scenes(5)}, "x", "reddit", "en").cast == ["r/stories", "u/throwaway"]
    system, user = build_prompt("a lost dog", "reddit", Settings(), [])
    assert "post title" in user and "u/" in user


def test_reddit_translation_keeps_the_handles():
    src = normalize({"title": "t", "cast": ["r/confessions", "u/otter"], "scenes": _scenes(4)}, "x", "reddit", "en")
    reply = {"title": "Hola", "cast": ["r/confesiones", "u/nutria"], "scenes": _scenes(4)}
    assert translate_script(FakeLLM(reply), src, "es").cast == ["r/confessions", "u/otter"]


def test_offline_reddit_story():
    s = offline_script("", Settings(), "reddit")
    assert s.style == "reddit" and s.cast == ["r/confessions", "u/quiet_otter22"]
    assert s.scenes[0].narration.startswith("Am I wrong") and len(s.scenes) == 8


RUBRIC_HIGH = {"hook": 9, "curiosity": 8, "pacing": 8, "specificity": 8, "payoff": 8, "accuracy": 9}
RUBRIC_LOW = {"hook": 4, "curiosity": 5, "pacing": 5, "specificity": 4, "payoff": 5, "accuracy": 7}


def _better(title="Better"):
    return {"title": title, "hook_text": "WOW", "cast": [], "scenes": _scenes(5, 9), "description": "d",
            "hashtags": ["#cats"], "tags": ["cats"], "category": "pets"}


def test_rubric_is_a_weighted_score():
    assert rubric_score(RUBRIC_HIGH) == 84
    assert rubric_score({k: 10 for k in RUBRIC_HIGH}) == 100
    assert rubric_score({"hook": 10}) == 65  # missing parts count as average (5)
    assert rubric_score("nonsense") is None


def test_the_stored_score_belongs_to_the_script_that_is_used():
    replies = iter([{"rubric": RUBRIC_LOW, "issues": ["Weak hook"], "script": _better()},   # review the draft
                    {"rubric": RUBRIC_HIGH, "issues": ["Ending could be punchier"]}])      # grade the rewrite
    llm = FakeLLM(lambda user: next(replies))
    out = review_script(llm, _draft(), Settings(target_seconds=16))
    assert out.title == "Better" and out.score == 84 and out.rubric["hook"] == 9
    assert out.review[0] == "Ending could be punchier"  # what is still weak in the final script
    assert llm.calls[1]["schema"]["required"] == ["rubric", "issues"]


def test_a_rewrite_that_scores_lower_is_thrown_away():
    replies = iter([{"rubric": RUBRIC_HIGH, "issues": ["Minor"], "script": _better("Worse")},
                    {"rubric": RUBRIC_LOW, "issues": ["Lost the hook"]}])
    out = review_script(FakeLLM(lambda user: next(replies)), _draft(), Settings(target_seconds=16))
    assert out.title == "Draft" and out.score == 84


def test_extra_rounds_until_the_target_score():
    replies = iter([{"rubric": RUBRIC_LOW, "issues": ["a"], "script": _better("Round 1")},
                    {"rubric": {**RUBRIC_LOW, "hook": 7}, "issues": ["b"]},                 # 59 < target
                    {"rubric": {**RUBRIC_LOW, "hook": 7}, "issues": ["b"], "script": _better("Round 2")},
                    {"rubric": RUBRIC_HIGH, "issues": []}])                                 # 84 >= 80: stop
    llm = FakeLLM(lambda user: next(replies))
    out = review_script(llm, _draft(), Settings(target_seconds=16, script_review_rounds=3))
    assert out.title == "Round 2" and out.score == 84 and len(llm.calls) == 4


def test_review_prompt_carries_the_automatic_checks():
    llm = FakeLLM({"rubric": RUBRIC_HIGH, "issues": []})
    hook = "Hey guys, welcome back to the channel, today we are going to talk about something really cool."
    draft = normalize({"title": "D", "scenes": [{"narration": hook, "search_query": "x"}] + _scenes(3)},
                      "cats", "facts", "en")
    review_script(llm, draft, Settings(script_review="score", target_seconds=16))
    user = llm.calls[0]["user"]
    assert "Automatic checks already found" in user and "greeting" in user and "first spoken sentence" in user


def test_lint_finds_the_obvious_problems():
    script = normalize({"title": "T", "scenes": [
        {"narration": "Hello and welcome, this is a video about cats and the things cats really do.",
         "search_query": "cat"},
        {"narration": "Cats sleep. Cats basically sleep a lot, really, just sleep, actually.", "search_query": "cat"},
    ]}, "pets", "facts", "en")
    found = " ".join(lint_script(script, Settings(target_seconds=40)))
    assert "greeting" in found and "filler" in found
    assert "No concrete number" in found and "words for a 40-second video" in found
    good = normalize({"title": "T", "scenes": [
        {"narration": "Cats sleep sixteen hours a day.", "search_query": "cat"},
        {"narration": "Which fact surprised you? Follow for more.", "search_query": "cat"},
    ]}, "pets", "facts", "en")
    assert not [c for c in lint_script(good, Settings(target_seconds=5)) if "call to action" in c or "number" in c]


def test_lint_judges_the_opening_sentence_and_accepts_a_closing_question():
    script = normalize({"title": "T", "scenes": [
        {"narration": "Octopus blood is blue. It carries oxygen with copper instead of iron, which works far "
                      "better in cold water with little oxygen.", "search_query": "octopus"},
        {"narration": "What's the weirdest animal fact you've heard?", "search_query": "ocean"},
    ]}, "octopus", "facts", "en")
    found = " ".join(lint_script(script, Settings(target_seconds=10)))
    assert "first spoken sentence" not in found  # "Octopus blood is blue." is 4 words
    assert "call to action" not in found         # a question invites comments



def test_lint_flags_reused_nonadjacent_visuals_and_title_promise_drift():
    script = normalize({"title": "The Secret Door Behind My Wardrobe",
        "scenes": [
            {"narration": "Every night, someone knocked three times.", "search_query": "bedroom wardrobe door",
             "image_prompt": "A narrow bedroom at night with a wardrobe door in the foreground."},
            {"narration": "My dad laughed when I told him.", "search_query": "father laughing bedroom",
             "image_prompt": "A father laughs beside a bedroom doorway."},
            {"narration": "Last night, I finally opened the door.", "search_query": "bedroom wardrobe door",
             "image_prompt": "A hand slowly opens the same wardrobe door in a dark bedroom."},
        ]}, "wardrobe mystery", "story", "en")
    findings = " ".join(lint_script(script, Settings(target_seconds=10)))
    assert "Title and spoken opening" in findings
    assert "reuse the same visual search" in findings


def test_lint_flags_cta_only_ending_and_underspecified_visuals():
    script = normalize({"title": "The Octopus Escape", "scenes": [
        {"narration": "The octopus squeezed through a tiny gap in the tank.", "search_query": "octopus",
         "image_prompt": "octopus"},
        {"narration": "Follow for more strange animal stories.", "search_query": "octopus",
         "image_prompt": "octopus"},
    ]}, "octopus escape", "story", "en")
    findings = " ".join(lint_script(script, Settings(target_seconds=5)))
    assert "final beat leans on a CTA" in findings
    assert "vague visual search" in findings
    assert "specific visual prompt" in findings


def test_lint_flags_word_echoes_inside_a_sentence():
    script = normalize({"title": "The Tiny City", "scenes": [
        {"narration": "A bustling city bustles behind the wardrobe door.",
         "search_query": "miniature city wardrobe", "image_prompt": "A miniature city glowing behind a wardrobe door, close-up."},
        {"narration": "Its leader points to a crack in the wall.",
         "search_query": "tiny leader wall crack", "image_prompt": "A tiny leader pointing at a crack in a miniature wall."},
    ]}, "wardrobe mystery", "story", "en")
    findings = " ".join(lint_script(script, Settings(target_seconds=8)))
    assert "word-echo" in findings


def test_story_prompts_require_logic_and_originality_audits():
    _, writer = build_prompt("a tiny door behind a wardrobe", "story", Settings(), [])
    assert "FICTION LOGIC AUDIT" in writer
    assert "ORIGINALITY OVER STOCK TWISTS" in writer
    script = normalize({"title": "The Tiny City", "scenes": [
        {"narration": "A tiny city appeared behind the wardrobe.", "search_query": "tiny city wardrobe",
         "image_prompt": "A tiny city glowing behind a wardrobe, wide shot."},
    ]}, "wardrobe mystery", "story", "en")
    from purffle_shorts.script import review_prompt
    _, editor = review_prompt(script, Settings(), rewrite=True)
    assert "sentence-level redundancy audit" in editor
    assert "causal chain" in editor



def test_story_prompt_checks_physical_logic_and_dangling_implications():
    _, writer = build_prompt("a trapped sparrow behind a tiny wardrobe door", "story", Settings(), [])
    assert "physical geography and scale" in writer
    assert "connect its presence to the opening disturbance" in writer
    from purffle_shorts.script import review_prompt
    draft = normalize({"title": "The Sparrow Behind My Wardrobe", "scenes": [
        {"narration": "Behind my wardrobe was a door the size of a cereal box.", "search_query": "tiny wardrobe door",
         "image_prompt": "A tiny wooden door hidden behind a bedroom wardrobe, close-up."},
        {"narration": "Every night at two, I heard three knocks.", "search_query": "bedroom clock night",
         "image_prompt": "A bedside clock showing two at night beside a wardrobe."},
        {"narration": "I found a sparrow trapped inside and let it fly out the window.", "search_query": "sparrow flying bedroom window",
         "image_prompt": "A small sparrow flying through an open bedroom window at night."},
        {"narration": "The knocking stopped. I leave the window open, just in case.", "search_query": "open bedroom window",
         "image_prompt": "An open bedroom window with curtains moving in the night breeze."},
    ]}, "tiny door sparrow", "story", "en")
    findings = " ".join(lint_script(draft, Settings(target_seconds=12)))
    assert "vague dangling implication" in findings
    _, editor = review_prompt(draft, Settings(), rewrite=True)
    assert "Check physical scale, access, object placement" in editor
    assert "what the character fears and why" in editor


def test_fiction_logic_audits_check_survival_time_and_handwavy_explanations():
    _, writer = build_prompt("a hamster trapped behind a tiny door all summer", "story", Settings(), [])
    assert "physical geography and scale" in writer
    assert "could plausibly know and do" in writer
    assert "survive the stated duration" in writer
    assert "Never patch a contradiction with a hand-wavy line" in writer

    draft = normalize({"title": "The Hamster Behind My Wardrobe", "scenes": [
        {"narration": "My hamster vanished in June.", "search_query": "empty hamster cage",
         "image_prompt": "An empty hamster cage in a bedroom, wide shot, morning light."},
        {"narration": "In September, I found him trapped behind a tiny door, alive on crumbs.", "search_query": "hamster tiny door",
         "image_prompt": "A thin hamster behind a tiny wooden door inside a wall, close-up, dim light."},
        {"narration": "I carried him back to his cage and he slept.", "search_query": "hamster cage",
         "image_prompt": "A tired hamster resting in a clean cage, medium shot, soft bedroom light."},
    ]}, "hamster behind wardrobe", "story", "en")
    from purffle_shorts.script import review_prompt
    _, editor = review_prompt(draft, Settings(), rewrite=True)
    assert "HARD PLAUSIBILITY CHECK" in editor
    assert "biologically impossible duration" in editor
    assert "explicit supernatural rule" in editor


def test_lint_flags_unexplained_animal_entry_and_knocking_mechanism():
    draft = normalize({"title": "The Tiny Door Behind My Wardrobe", "scenes": [
        {"narration": "Behind my wardrobe a tiny sealed door hid silently.",
         "search_query": "wardrobe tiny door",
         "image_prompt": "A tiny sealed wooden door behind a bedroom wardrobe, wide shot, dim light."},
        {"narration": "Every night at two a loud sharp knock echoed.",
         "search_query": "tiny door at night",
         "image_prompt": "A small wooden door rattling in a dark bedroom, medium shot, moonlight."},
        {"narration": "I pressed my ear and heard faint scratching.",
         "search_query": "ear against wooden door",
         "image_prompt": "A person listening against a tiny wooden door, close shot, dark bedroom."},
        {"narration": "Curiosity won, so I pried it open with an old screwdriver.",
         "search_query": "screwdriver opening tiny door",
         "image_prompt": "A hand prying open a tiny wooden door with an old screwdriver, close-up."},
        {"narration": "Inside a shivering kitten's tiny paw was stuck on a nail.",
         "search_query": "kitten paw rusty nail",
         "image_prompt": "A shivering kitten with one paw caught on a rusty nail in a narrow wall gap, close-up."},
        {"narration": "I freed the paw and the kitten bolted out.",
         "search_query": "kitten escaping wall gap",
         "image_prompt": "A small kitten darting out of a narrow wall cavity into a bedroom, low angle."},
        {"narration": "The knocking stopped completely, replaced by a soft purr.",
         "search_query": "kitten purring bedroom",
         "image_prompt": "A rescued kitten purring on a bedroom floor, medium shot, warm light."},
    ]}, "kitten behind wardrobe", "story", "en")

    findings = lint_script(draft, Settings(target_seconds=30))
    assert any("never explains how it entered" in finding for finding in findings)
    assert any("knocking is not physically connected" in finding for finding in findings)

    # Confirm the real Script Doctor prompt receives the deterministic findings.
    from purffle_shorts.script import review_prompt
    _, editor = review_prompt(draft, Settings(), rewrite=True, checks=findings)
    assert "Automatic checks already found:" in editor
    assert "never explains how it entered" in editor
    assert "knocking is not physically connected" in editor

    # Positive control: once entry and the sound mechanism are actually explained,
    # those two continuity warnings should disappear.
    draft.scenes[4].narration = "A narrow gap let the kitten crawl inside, where its paw caught on a nail."
    draft.scenes[5].narration = "Each time it struggled, its body struck the wooden panel."
    resolved_findings = lint_script(draft, Settings(target_seconds=30))
    assert not any("never explains how it entered" in finding for finding in resolved_findings)
    assert not any("knocking is not physically connected" in finding for finding in resolved_findings)


def test_story_scene_architecture_prompt_is_explicit():
    _, writer = build_prompt("a door behind a wardrobe that knocks back", "story", Settings(), [])
    assert "STORY SCENE ARCHITECTURE" in writer
    assert "what choice was made, and what changed afterward" in writer
    assert "causal chain: anomaly -> evidence -> discovery -> choice -> consequence" in writer
    assert "VISUALS ARE YOUR JOB, NOT THE USER'S" in writer
    assert "shot size/angle, lighting" in writer
