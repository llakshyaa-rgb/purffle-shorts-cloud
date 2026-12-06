from purffle_shorts.creative_director import direct
from purffle_shorts.script import Scene, Script


def test_factual_fallback_does_not_turn_generic_why_into_a_diagram():
    scene = Scene(
        narration="Why Saturn is less dense than water.",
        search_query="Saturn planet atmosphere",
        image_prompt="Saturn with its rings",
    )
    script = Script(topic="Saturn", title="Saturn", hook_text="", scenes=[scene],
                    description="", style="facts")
    assert direct(script, None)[0]["visual_mode"] == "footage"


def test_mechanism_can_still_use_a_diagram():
    scene = Scene(
        narration="Gravity pulls the Moon inward while its sideways motion keeps it in orbit.",
        search_query="gravity pulls moon orbit mechanism",
        image_prompt="Moon orbit around Earth",
    )
    script = Script(topic="Orbit", title="Orbit", hook_text="", scenes=[scene],
                    description="", style="explainer")
    assert direct(script, None)[0]["visual_mode"] == "diagram"


def test_each_format_gets_its_own_visual_grammar_not_colour_variants():
    from purffle_shorts.creative_director import _choose_reel_treatment

    script = Script(topic="A story", title="A story", hook_text="", scenes=[],
                    description="", style="fantasy")
    fantasy, fantasy_rules = _choose_reel_treatment(script)
    script.style = "facts"
    facts, facts_rules = _choose_reel_treatment(script)
    script.style = "chat"
    chat, chat_rules = _choose_reel_treatment(script)

    assert len({fantasy, facts, chat}) == 3
    assert "continuous fictional film" in fantasy_rules
    assert "real-world footage" in facts_rules
    assert "messaging interface" in chat_rules
