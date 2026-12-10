#!/usr/bin/env python3
"""Optional Pillow overlay asset bridge for the Rust renderer.

Uses the exact reference Pillow components from purffle_shorts.overlays. If Pillow or
its optional fonts are unavailable, exits successfully with an empty asset map so the
Rust FFmpeg fallback remains usable.
"""
from __future__ import annotations
import json, sys
from pathlib import Path

def main() -> int:
    payload=json.loads(sys.argv[1])
    out=Path(sys.argv[2]); out.mkdir(parents=True,exist_ok=True)
    width,height=int(payload.get("width",1080)),int(payload.get("height",1920))
    language=str(payload.get("language","en"))
    total=float(payload.get("total",0))
    try:
        from purffle_shorts.config import Settings
        from purffle_shorts.overlays import (
            ChatMessage, ChatScreen, resolve_font, post_card_png,
            creator_panel_png, number_badge_png, hook_png, cta_png, watermark_png,
        )
        settings=Settings.from_env().with_overrides(resolution=(width,height),language=language)
        font,_=resolve_font(settings,"sans")
        assets={}

        for i,item in enumerate(payload.get("overlays",[])):
            kind=str(item.get("kind","")).lower()
            if kind=="chat":
                messages=item.get("messages") or []
                speakers=item.get("message_speakers") or []
                times=item.get("message_times") or []
                chat=[ChatMessage(
                    speaker=str(speakers[n]) if n<len(speakers) else ("A" if n%2==0 else "B"),
                    text=str(message),
                    start=max(0.0,min(total,float(times[n]) if n<len(times) else total*n/max(1,len(messages))))
                ) for n,message in enumerate(messages) if str(message).strip()]
                if chat:
                    screen=ChatScreen(settings,font,str(item.get("secondary") or "Unknown"))
                    path=screen.build(chat,total,out/f"chat_{i:02d}")
                    assets[str(i)]={"path":str(path.resolve()),"concat":True,"x":screen.x,"y":screen.y}
            elif kind in ("reddit","post_card"):
                path, x, y=post_card_png(settings,font,
                    str(item.get("secondary") or "r/story"),
                    str(item.get("body") or "u/creator"),
                    str(item.get("text") or "A story worth sharing"),
                    out/f"reddit_{i:02d}.png")
                assets[str(i)]={"path":str(path.resolve()),"concat":False,"x":x,"y":y}
            elif kind in ("creator_panel","panel"):
                path,x,y=creator_panel_png(settings,font,
                    str(item.get("text") or "INSIDE THE STORY"),
                    str(item.get("secondary") or ""),
                    str(item.get("body") or ""),
                    i,out/f"creator_{i:02d}.png")
                assets[str(i)]={"path":str(path.resolve()),"concat":False,"x":x,"y":y}
            elif kind in ("number_badge","badge"):
                try: number=max(1,int("".join(ch for ch in str(item.get("text","1")) if ch.isdigit()) or "1"))
                except ValueError: number=1
                path,x,y=number_badge_png(settings,number,out/f"badge_{i:02d}.png")
                assets[str(i)]={"path":str(path.resolve()),"concat":False,"x":x,"y":y}
            elif kind in ("hook","callout","watermark"):
                from PIL import Image
                ui_font,_=resolve_font(settings,"anton" if settings.caption_uppercase else "sans")
                if kind=="hook":
                    path,y=hook_png(settings,ui_font,str(item.get("text") or ""),out/f"hook_{i:02d}.png",y_ratio=0.15,max_lines=3)
                elif kind=="callout":
                    path,y=cta_png(settings,ui_font,str(item.get("text") or ""),out/f"cta_{i:02d}.png",y_ratio=0.18)
                else:
                    path,y=watermark_png(settings,ui_font,str(item.get("text") or ""),out/f"watermark_{i:02d}.png")
                x=(width-Image.open(path).width)//2
                assets[str(i)]={"path":str(path.resolve()),"concat":False,"x":x,"y":y}
        print(json.dumps(assets))
    except Exception as exc:
        # The FFmpeg-native fallback is intentionally non-fatal.
        print(json.dumps({"_warning":str(exc)}))
    return 0

if __name__=="__main__":
    raise SystemExit(main())
