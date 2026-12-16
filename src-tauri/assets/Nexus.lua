--[[
	Nexus.lua - MultiAlt account control client.

	Run this inside each Roblox client with a tool that can run Lua scripts. It
	connects back to the Nexus server of MultiAlt (Nexus page > Start) over a
	WebSocket and runs the commands sent from the app. MultiAlt itself never
	injects anything into Roblox.

	Other scripts reach it through the global `Nexus`:
		Nexus:Log("hello")                 -- shows up in the page's Output
		Nexus:OnButtonClick("Go", fn)      -- after Nexus:CreateButton("Go", "Go!")
		Nexus:AddCommand("name", fn)       -- handles "name <argument>" from the app

	Set the global `Nexus_Version` before running this file to connect later
	yourself (`Nexus:Connect(host)`); set `NoShutdown` to keep a disconnected
	client open.

	Port (Nexus page > Settings): the file exported by MultiAlt connects to
	the port the app uses; save it again after changing the port.

	Connection password (Nexus page > Settings): the file exported by MultiAlt
	already carries it below; a script can also set the global
	`Nexus_Password` before running this file.
]]

local NEXUS_PASSWORD = ""
-- Filled by MultiAlt when you save this file with a port other than 5242.
local NEXUS_HOST = ""

local Players = game:GetService("Players")
local HttpService = game:GetService("HttpService")
local GuiService = game:GetService("GuiService")
local TeleportService = game:GetService("TeleportService")
local UserInputService = game:GetService("UserInputService")
local RunService = game:GetService("RunService")

local env = getgenv()

-- Running the file again replaces the previous instance.
if env.Nexus and type(env.Nexus.Stop) == "function" then
	pcall(function()
		env.Nexus:Stop()
	end)
end

local function isDisconnectCode(code)
	return code and code.Value >= Enum.ConnectionError.DisconnectErrors.Value
end

if not game:IsLoaded() then
	-- A client stuck on the loading screen for a minute is closed (unless
	-- NoShutdown is set), so a relaunch can take its place.
	task.delay(60, function()
		if env.NoShutdown then
			return
		end
		if not game:IsLoaded() or isDisconnectCode(GuiService:GetErrorCode()) then
			game:Shutdown()
		end
	end)
	game.Loaded:Wait()
end

-- The executor's WebSocket.
local connectSocket
if syn and syn.websocket and syn.websocket.connect then
	connectSocket = syn.websocket.connect
elseif Krnl then
	repeat
		task.wait()
	until Krnl.WebSocket and Krnl.WebSocket.connect
	connectSocket = Krnl.WebSocket.connect
elseif WebSocket and WebSocket.connect then
	connectSocket = WebSocket.connect
end

if not connectSocket then
	if messagebox then
		local executorName = identifyexecutor and identifyexecutor() or "UNKNOWN"
		messagebox(
			"Nexus encountered an error while launching!\n\nYour tool (" .. tostring(executorName) .. ") is not supported",
			"Roblox Account Manager",
			0
		)
	end
	return
end

-- A tiny signal: Connect(fn), Fire(...), Wait().
local Signal = {}
Signal.__index = Signal

function Signal.new()
	return setmetatable({ handlers = {}, waiting = {} }, Signal)
end

function Signal:Connect(handler)
	local entry = { fn = handler }
	table.insert(self.handlers, entry)
	return {
		Disconnect = function()
			local index = table.find(self.handlers, entry)
			if index then
				table.remove(self.handlers, index)
			end
		end,
	}
end

function Signal:Fire(...)
	for _, entry in ipairs(table.clone(self.handlers)) do
		task.spawn(entry.fn, ...)
	end
	local waiting = self.waiting
	self.waiting = {}
	for _, thread in ipairs(waiting) do
		task.spawn(thread, ...)
	end
end

function Signal:Wait()
	table.insert(self.waiting, coroutine.running())
	return coroutine.yield()
end

local LocalPlayer
repeat
	LocalPlayer = Players.LocalPlayer
	if not LocalPlayer then
		task.wait()
	end
until LocalPlayer
task.wait(0.5)

local UserGameSettings = UserSettings():GetService("UserGameSettings")
local savedVolume = UserGameSettings.MasterVolume

local Nexus = {
	Connected = Signal.new(),
	Disconnected = Signal.new(),
	MessageReceived = Signal.new(),

	Commands = {},
	Connections = {},

	IsConnected = false,
	Socket = nil,
	Terminated = false,

	ShutdownTime = 45,
	ShutdownOnTeleportError = true,
}

local function joinArgs(...)
	local parts = {}
	for i = 1, select("#", ...) do
		parts[#parts + 1] = tostring((select(i, ...)))
	end
	return table.concat(parts, " ")
end

function Nexus:Send(Command, Payload)
	assert(self.Socket ~= nil and self.IsConnected, "Nexus is not connected")
	assert(type(Command) == "string", "Command must be a string")
	assert(Payload == nil or type(Payload) == "table", "Payload must be a table")
	self.Socket:Send(HttpService:JSONEncode({ Name = Command, Payload = Payload }))
end

-- Values go out as text: the server reads every payload value as a string.
function Nexus:SetAutoRelaunch(Enabled)
	self:Send("SetAutoRelaunch", { Content = Enabled and "true" or "false" })
end

function Nexus:SetPlaceId(PlaceId)
	self:Send("SetPlaceId", { Content = tostring(PlaceId) })
end

function Nexus:SetJobId(JobId)
	self:Send("SetJobId", { Content = tostring(JobId) })
end

function Nexus:SetRelaunch(Seconds)
	self:Send("SetRelaunch", { Seconds = tostring(Seconds) })
end

function Nexus:Echo(Message)
	self:Send("Echo", { Content = tostring(Message) })
end

function Nexus:Log(...)
	self:Send("Log", { Content = joinArgs(...) })
end

-- Client-made controls on the Nexus page.
function Nexus:CreateElement(ElementType, Name, Content, Size, Margins, Extra)
	assert(type(Name) == "string" and Name:match("^%w+$"), "Name must be letters, digits or _ only")
	assert(type(Content) == "string", "Content must be a string")
	assert(Size == nil or (type(Size) == "table" and #Size == 2), "Size must be a table of 2 numbers")
	assert(Margins == nil or (type(Margins) == "table" and #Margins == 4), "Margins must be a table of 4 numbers")

	local payload = { Name = Name, Content = Content }
	if Size then
		payload.Size = table.concat(Size, ",")
	end
	if Margins then
		payload.Margin = table.concat(Margins, ",")
	end
	if type(Extra) == "table" then
		for key, value in pairs(Extra) do
			payload[key] = tostring(value)
		end
	end
	self:Send(ElementType, payload)
end

function Nexus:CreateButton(Name, Content, Size, Margins)
	self:CreateElement("CreateButton", Name, Content, Size, Margins)
end

function Nexus:CreateTextBox(Name, Content, Size, Margins)
	self:CreateElement("CreateTextBox", Name, Content, Size, Margins)
end

function Nexus:CreateLabel(Name, Content, Size, Margins)
	self:CreateElement("CreateLabel", Name, Content, Size, Margins)
end

function Nexus:CreateNumeric(Name, Value, DecimalPlaces, Increment, Size, Margins)
	self:CreateElement("CreateNumeric", Name, tostring(Value), Size, Margins, {
		DecimalPlaces = DecimalPlaces,
		Increment = Increment,
	})
end

function Nexus:NewLine()
	self:Send("NewLine")
end

-- Waits for the next message starting with Header and returns the rest.
-- With Message, sends it once the wait is in place.
function Nexus:WaitForMessage(Header, Message, Payload)
	local thread = coroutine.running()
	local listener
	listener = self.MessageReceived:Connect(function(received)
		if listener and received:sub(1, #Header) == Header then
			listener.Disconnect()
			listener = nil
			task.spawn(thread, received:sub(#Header + 1))
		end
	end)
	if Message then
		self:Send(Message, Payload)
	end
	return coroutine.yield()
end

function Nexus:GetText(Name)
	return self:WaitForMessage("ElementText:", "GetText", { Name = Name })
end

function Nexus:AddCommand(Name, Handler)
	self.Commands[Name] = Handler
end

function Nexus:RemoveCommand(Name)
	self.Commands[Name] = nil
end

function Nexus:OnButtonClick(Name, Handler)
	self:AddCommand("ButtonClicked:" .. Name, Handler)
end

local function dropListeners()
	for _, connection in ipairs(Nexus.Connections) do
		pcall(function()
			connection:Disconnect()
		end)
	end
	table.clear(Nexus.Connections)
end

local function markDisconnected()
	if Nexus.IsConnected then
		Nexus.IsConnected = false
		Nexus.Disconnected:Fire()
	end
end

-- "command argument" -> Commands[command](argument); a message without a
-- space is looked up whole (that is how "ButtonClicked:<Name>" arrives).
local function dispatch(message)
	Nexus.MessageReceived:Fire(message)

	local space = message:find(" ", 1, true)
	local command, argument
	if space then
		command = message:sub(1, space - 1):lower()
		argument = message:sub(space + 1)
	else
		command = message
		argument = message
	end

	local handler = Nexus.Commands[command]
	if handler then
		local ok, problem = pcall(handler, argument)
		if not ok then
			pcall(Nexus.Log, Nexus, "Error with command `" .. command .. "`: " .. tostring(problem))
		end
	end
end

function Nexus:Connect(Host, Bypass)
	if self.IsConnected and not Bypass then
		return "Ignoring connection request, Nexus is already connected"
	end

	while true do
		dropListeners()
		markDisconnected()
		if self.Terminated then
			break
		end

		local address = ("ws://%s/Nexus?name=%s&id=%s&jobId=%s"):format(
			Host or (NEXUS_HOST ~= "" and NEXUS_HOST) or "localhost:5242",
			HttpService:UrlEncode(LocalPlayer.Name),
			tostring(LocalPlayer.UserId),
			HttpService:UrlEncode(game.JobId)
		)
		-- The executor's own name, for MultiAlt's "why does it not connect" (optional).
		local okName, executorName = pcall(function()
			return identifyexecutor and identifyexecutor()
		end)
		if okName and type(executorName) == "string" and executorName ~= "" then
			address = address .. ("&executor=%s"):format(HttpService:UrlEncode(executorName))
		end
		local password = env.Nexus_Password or NEXUS_PASSWORD
		if type(password) == "string" and password ~= "" then
			address = address .. ("&password=%s"):format(HttpService:UrlEncode(password))
		end
		local ok, socket = pcall(connectSocket, address)
		if not ok or not socket then
			task.wait(12)
			continue
		end

		self.Socket = socket
		self.IsConnected = true
		table.insert(self.Connections, socket.OnMessage:Connect(dispatch))
		table.insert(self.Connections, socket.OnClose:Connect(markDisconnected))
		self.Connected:Fire()

		-- Keep-alive; also tells the server the client is ready for commands.
		while self.IsConnected and not self.Terminated do
			local sent = pcall(self.Send, self, 'ping')
			if not sent then
				break
			end
			task.wait(1)
		end

		-- MultiAlt said why it turned this client away (see the "refused"
		-- command): wait before asking again instead of retrying at once.
		if self.Refused then
			self.Refused = nil
			task.wait(30)
		end
	end
end

function Nexus:Stop()
	self.IsConnected = false
	self.Terminated = true
	self.Disconnected:Fire()
	if self.Socket then
		pcall(function()
			self.Socket:Close()
		end)
	end
end

-- Default commands ------------------------------------------------------------

-- Sent by MultiAlt right before it closes a connection it does not accept
-- (account not on the Nexus list, or no name in the address).
Nexus:AddCommand("refused", function(reason)
	Nexus.Refused = true
	warn("[Nexus] MultiAlt refused this connection: " .. tostring(reason))
end)

Nexus:AddCommand("execute", function(source)
	local chunk, problem = loadstring(source)
	if not chunk then
		Nexus:Log(problem)
		return
	end
	local chunkEnv = getfenv(chunk)
	chunkEnv.Player = LocalPlayer
	local function relay(...)
		Nexus:Log(...)
	end
	chunkEnv.print = newcclosure and newcclosure(relay) or relay
	local ok, failure = pcall(chunk)
	if not ok then
		Nexus:Log(failure)
	end
end)

Nexus:AddCommand("teleport", function(argument)
	local placeId, jobId = argument:match("^%s*(%d+)%s*(%S*)")
	if not placeId then
		return
	end
	if jobId and jobId ~= "" then
		TeleportService:TeleportToPlaceInstance(tonumber(placeId), jobId, LocalPlayer)
	else
		TeleportService:Teleport(tonumber(placeId), LocalPlayer)
	end
end)

Nexus:AddCommand("rejoin", function()
	TeleportService:TeleportToPlaceInstance(game.PlaceId, game.JobId, LocalPlayer)
end)

Nexus:AddCommand("mute", function()
	if UserGameSettings.MasterVolume > savedVolume + 0.01 then
		savedVolume = UserGameSettings.MasterVolume
	end
	UserGameSettings.MasterVolume = 0
end)

Nexus:AddCommand("unmute", function()
	UserGameSettings.MasterVolume = savedVolume
end)

-- Low-performance mode: 3D off, lowest quality and a frame cap while the
-- window is in the background; back to normal while it has focus.
local function performance(argument)
	if env._PERF then
		return
	end
	env._PERF = true
	env._TARGETFPS = tonumber(argument) or 8

	local renderSettings = settings().Rendering
	local previousQuality = renderSettings.QualityLevel

	local function saveMode()
		RunService:Set3dRenderingEnabled(false)
		renderSettings.QualityLevel = 1
		setfpscap(env._TARGETFPS)
	end

	UserInputService.WindowFocused:Connect(function()
		RunService:Set3dRenderingEnabled(true)
		renderSettings.QualityLevel = previousQuality
		setfpscap(60)
	end)
	UserInputService.WindowFocusReleased:Connect(saveMode)
	saveMode()
end

Nexus:AddCommand("performance", performance)

-- Game crash / kick ---------------------------------------------------------

GuiService.ErrorMessageChanged:Connect(function()
	if env.NoShutdown then
		return
	end
	local code = GuiService:GetErrorCode()
	if not isDisconnectCode(code) then
		return
	end
	if not Nexus.ShutdownOnTeleportError and code.Value > Enum.ConnectionError.PlacelaunchOtherError.Value then
		return
	end
	task.delay(Nexus.ShutdownTime, function()
		game:Shutdown()
	end)
end)

-- The executor keeps the socket open across a teleport: close it ourselves.
LocalPlayer.OnTeleport:Connect(function(state)
	if state == Enum.TeleportState.Started and Nexus.IsConnected then
		Nexus:Stop()
	end
end)

env.Nexus = Nexus
env.performance = performance

if not env.Nexus_Version then
	task.spawn(function()
		Nexus:Connect()
	end)
end

return Nexus
