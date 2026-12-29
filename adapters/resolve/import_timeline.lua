
-- Imports each XML as a new timeline and compares its clips with the list above. Changes nothing
-- that is already in the project.
local function say(text) print("VFX Conform Manager: " .. text) end

local app = resolve or (Resolve and Resolve())
local project = app and app:GetProjectManager():GetCurrentProject()
if not project then
  say("open a project first, then run this again")
  return
end
local pool = project:GetMediaPool()

local function check(timeline, wanted)
  local there, any, right, odd = {}, {}, 0, 0
  for track = 1, timeline:GetTrackCount("video") do
    for _, item in ipairs(timeline:GetItemListInTrack("video", track) or {}) do
      there[track .. " " .. item:GetStart() .. " " .. item:GetDuration()] = item
      any[item:GetStart() .. " " .. item:GetDuration()] = item
    end
  end
  for _, c in ipairs(wanted) do
    local item = there[c.track .. " " .. c.from .. " " .. c.frames]
    local opened = not item and c.inside ~= nil
    for _, i in ipairs(opened and c.inside or {}) do opened = opened and any[i[1] .. " " .. i[2]] ~= nil end
    if opened then
      right = right + 1
      say(c.name .. " was opened into its " .. #c.inside .. " clips, and they are in place")
    elseif not item then
      odd = odd + 1
      say("NOT THERE  V" .. c.track .. " frame " .. c.from .. ", " .. c.frames .. " long  " .. c.name)
    else
      right = right + 1
      if c.file and not item:GetMediaPoolItem() then
        odd = odd + 1
        say("OFFLINE  V" .. c.track .. " frame " .. c.from .. "  " .. c.name)
      end
    end
  end
  say(right .. " of " .. #wanted .. " clips are where they should be" .. (odd == 0 and "" or "; " .. odd .. " to look at, named above"))
end

for _, t in ipairs(TIMELINES) do
  -- A project keeps the frame rate it had when its first timeline or clip came in.
  if project:GetTimelineCount() == 0 then
    project:SetSetting("timelineFrameRate", t.fps)
    project:SetSetting("timelineResolutionWidth", tostring(t.width))
    project:SetSetting("timelineResolutionHeight", tostring(t.height))
  end
  local fps = tostring(project:GetSetting("timelineFrameRate"))
  local timeline
  if math.abs((tonumber(fps:match("[%d%.]+")) or 0) - tonumber(t.fps)) > 0.01 then
    say(t.title .. " runs at " .. t.fps .. " and this project at " .. fps .. ". Make a new project and run this again")
  else
    timeline = pool:ImportTimelineFromFile(t.xml, { timelineName = t.title, importSourceClips = true })
    if not timeline then
      say("Resolve did not import " .. t.xml .. ". A timeline with this name may be there already")
    end
  end
  if timeline then
    project:SetCurrentTimeline(timeline)
    say("imported " .. t.title)
    check(timeline, t.clips)
  end
end
