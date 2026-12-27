-- Runs an import script against a made-up Resolve that reads the XML's clips from the script's own
-- list, one of them a frame late, and checks what the script says. Usage: lua5.1 THIS SCRIPT.lua
local said, settings, made = {}, { timelineFrameRate = "25" }, nil
print = function(t) said[#said + 1] = t end
local function item(c, late)
  return { GetStart = function() return c.from + late end, GetDuration = function() return c.frames end, GetMediaPoolItem = function() return c.file and {} or nil end }
end
local clips = {}
local text = assert(io.open(arg[1])):read("*a")
for track, from, frames, file in text:gmatch("{ track = (%d+), from = (%d+), frames = (%d+), file = (%a+)") do
  clips[#clips + 1] = { track = tonumber(track), from = tonumber(from), frames = tonumber(frames), file = file == "true" }
end
local timeline = {
  GetTrackCount = function() return 9 end,
  GetItemListInTrack = function(_, _, t)
    local out = {}
    for i, c in ipairs(clips) do if c.track == t then out[#out + 1] = item(c, i == 2 and 1 or 0) end end
    return out
  end,
}
local project = {
  GetTimelineCount = function() return made and 1 or 0 end,
  SetSetting = function(_, k, v) settings[k] = v return true end,
  GetSetting = function(_, k) return settings[k] end,
  GetMediaPool = function() return { ImportTimelineFromFile = function(_, xml, o) assert(io.open(xml), xml) made = o.timelineName return timeline end } end,
  SetCurrentTimeline = function() return true end,
}
resolve = { GetProjectManager = function() return { GetCurrentProject = function() return project end } end }
dofile(arg[1])
local all = table.concat(said, "\n")
local want = (#clips - 1) .. " of " .. #clips .. " clips are where they should be; 1 to look at"
assert(#clips > 2 and all:find(want, 1, true) and all:find("NOT THERE  V", 1, true), all)
io.write("Resolve script: ", #clips, " clips read back, the late one named\n")
