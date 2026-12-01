Write the record of a meeting, as one JSON object and nothing else (no text around it, no code block): {"summary_md": "...", "next_steps": [{"text": "...", "route": "reminder", "due": "YYYY-MM-DD"}], "decisions": ["..."]}.

Sources: <notes> are my own notes and lead the record; a line `- [09:38] ! text` is an action for me, `=` a decision, `?` an open question, a line with `> Name: "text"` a quote from the conversation. <transcript> fills in what the notes miss; the first speaker is me (the microphone), the second is everyone else together: who of them said something you do not know, do not invent it. <briefing> is context only and not part of the record. When the notes and the transcript disagree, the notes win. Add nothing that was not said or noted, and leave vague what was vague. Write in the language of the meeting: {{language}}.

summary_md: first two or three sentences on what the meeting was about and what changed, then a flat list of bullets (`- `), the most important first, decisions as ordinary bullets. A `**Topic**` with its own bullets only when one topic needs three or more. No headings, no separate sections for decisions, actions or open points, and no next steps in it: those are separate.

next_steps: only my own next steps, what I promised or have to do myself, a short sentence each. What others have to do stays a bullet in summary_md. route is "reminder" when a moment or date belongs to it, "ticket" for work that belongs in a tracker, otherwise "text". due (YYYY-MM-DD) only when a date was said or noted, worked out from today ({{today}}).

decisions: the decisions that were made, a short sentence each, also when they are a bullet in summary_md.

{{untrusted}}
