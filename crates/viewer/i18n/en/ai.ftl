ai-ask = Ask AI About This
    .hint = Point at it in the AI Chat, and write what you want to know
ai-chat = Chat
ai-no-connection = There is no connection to a model.
ai-other-api = This chat was over the {$was} API, and can only go on over that. Begin a new one to use this server.
ai-retrying = {$why}. Trying again in {$seconds} s.
ai-summing-up = The chat got long: it is being summed up.
ai-given = From the knowledge base: {$files}
ai-summed-up = The chat got longer than the model can take. It goes on with a summary of what was said before this.
ai-silent = The model had nothing to say.
ai-cut-off = The answer got as long as one can be, and stops here.
ai-go-on = Go On
ai-refused-why = The model does not answer this. It says: {$why}
ai-refused = The model does not answer this.
ai-stopped = Stopped.
ai-again = Try Again
ai-rounds = It called tools {$n} times in a row.
ai-does-call = Call {$name}
ai-no-keyring = the system has no keyring
ai-key-variable = The environment variable {$name} is not set
ai-key-missing = The keyring of the system has no key for {$host}
ai-key-unread = The keyring of the system cannot be read: {$why}
ai-key-not-kept = The keyring of the system cannot keep the key: {$why}
ai-mark-script = The script "{$script}", which made this, was written by an AI.
ai-mark-from = This was made from "{$name}", and the script "{$script}" that made that was written by an AI.
ai-review = Review Script…
    .hint = Read it, and take the label away once you have checked it
ai-show-script = Show Script
    .hint = In the details beside the plots, with what it made
ai-explained = AI Explained
ai-generated = AI-Generated
ai-check = Check what it does before you rely on what it says.
ai-written-by = Written by
ai-label =
    .hint = An AI had a part in this: click to see which
ai-copy =
    .hint = Copy this
ai-no-list = The server does not say which models it has.
ai-chat-not-kept = The chat is not kept: {$why}
ai-chat-not-deleted = The chat cannot be deleted: {$why}
ai-chat-not-renamed = The chat cannot be renamed: {$why}
ai-name-it = {$why} Write the name of the one to use.
ai-chat-unread = The chat cannot be read: {$why}
ai-does-own = Run your tool {$name}
ai-does-own-with = Run your tool {$name} ({$given})
ai-own-unread = Your tools for the AI cannot be read: {$why}
ai-own-left-out = The tool {$file} for the AI is left out: {$why}
ai-own-twice = another one is called {$name} as well
ai-no-answer = Python did not answer
ai-close =
    .hint = Close the AI Chat
ai-settings =
    .hint = The server, its key, and chats
ai-chats =
    .hint = Earlier chats
ai-new =
    .hint = New chat
ai-title = AI Chat
ai-about = A language model answers here. It looks at your files and works the viewer with tools, and each one it uses has a line in the chat. It can be wrong: check what matters.
ai-about-goes = What you write, and what it looks at to answer, goes to {$host}.
ai-connection = Connection
ai-model = Model
    .hint = The model that answers, of those the server has
ai-no-chats = There are no earlier chats.
ai-no-chats-kept = There are no earlier chats: they are not kept, as is set in the settings of the chat.
ai-delete-sure = Delete this chat?
ai-delete = Delete
    .hint = With the scripts it wrote that you did not save
ai-delete-chat =
    .hint = Delete this chat…
ai-rename-chat =
    .hint = Rename this chat
ai-chat-name = Name of the chat
ai-begin = Ask about your data
ai-begin-about = It can look at the files that are open, plot, mark and derive for you, and write scripts where none fits.
ai-try-files = What is in the files that are open?
ai-try-large = Where are large values in {$series}?
ai-try-compare = Compare {$series} with …
ai-thinking = Thinking
ai-thought = Thought
ai-denied = not allowed
ai-stopped-here = stopped
ai-waits-here = waits
ai-saved-as = Saved as {$script}
ai-went-wrong = What went wrong
ai-returned = Returned
ai-tool = Tool: {$tool}
ai-ask-script = Use this script?
ai-ask-own = Run your tool?
ai-ask-code = Run this code?
ai-ask-note = Write this down?
ai-ask-other = Allow this?
ai-ask-script-about = A language model wrote this script. It is not used before you allow it, and what it makes has the AI label.
ai-ask-own-about = A language model wants to run this tool of yours, with what it wrote here. Nothing runs before you allow it.
ai-ask-code-about = A language model wrote this code. Nothing of it runs before you allow it.
ai-ask-note-about = A language model wrote this text. It is not kept before you allow it, and later chats can read it then.
ai-ask-other-about = A language model wants to do this. Nothing changes before you allow it.
ai-rights = It runs with your rights, and can read, change and send whatever you can. Read it first.
ai-allow = Allow
ai-deny = Do Not Allow
ai-deny-about = Or write below what it should do instead
ai-asks-about = A language model needs to know this to go on. It gets what you answer, and nothing else.
ai-asks = The AI asks
ai-answer = Answer
ai-answer-below = Write the answer below
ai-answer-below-or = Or write an answer below
ai-save-script = Save to Scripts…
    .hint = It is a draft, and goes with this chat when that is deleted. Saved, it is among your own scripts
ai-save-script-title = Save to Scripts
ai-file-name = Name of the file
ai-folder-in = Folder in {$kind}
ai-keeps-label = It keeps its AI label. Once you have checked it, take that away under Options > Post Processing Settings.
ai-undo-more = Undo more than this?
ai-undo-since = Lose what was changed since?
ai-undo-about = Plots, the map or what was derived were changed since. That is taken back as well.
ai-undo-all = Undo All
ai-redo = Redo
    .hint = Have what the AI changed again
ai-undo = Undo Changes
    .hint = Have the plots, the map and what was derived as they were before. Files stay open or closed as they are
ai-undone = Undone
ai-prepares-question = Is about to ask something
ai-writes-code = Is writing code
ai-prepares-tool = Is about to use a tool
ai-waits = Waits for the model
ai-unconnected = There is no connection. {$why}
ai-connecting = Connecting
ai-set-ask-code = Ask before running code
    .hint = Python that the AI writes, and your own tools, only run once you allowed it
ai-set-ask-ui = Ask before changing the UI
    .hint = Plots, tabs, scripts and settings only change once you allowed it
ai-always-asks = It always asks before it opens or closes a file, and before it writes something down for later chats.
ai-approvals =
    .hint = What the AI has to ask you before it does it
ai-asks-both = Asks before both
ai-asks-code = Asks before code
ai-asks-ui = Asks before UI
ai-asks-nothing = Does not ask
ai-full =
    .hint = So much of what the model can take is used by this chat. Near the end the chat is summed up, and goes on with that
ai-pointing =
    .hint = You point at {$name}
ai-pointing-off =
    .hint = Not about this
ai-write-answer = Write an answer
ai-write-instead = Say what it should do instead
ai-write = Ask about your data
ai-stop =
    .hint = Stop what the AI does
ai-send = Send
    .hint = Send: Enter. Shift+Enter begins a new line
ai-choose-model = Choose a model
ai-about-here = What you write, and what it looks at to answer, stays on this computer.
ai-unconnected-to = There is no connection to {$name}. {$why}
ai-connecting-to = Connecting to {$name}
ai-here = this computer
ai-key-variable-none = Write the name of the environment variable that has the key.
ai-key-again = Write the key again to have it kept somewhere else.
ai-connect-title = Connect a model
ai-connect-about = The AI Chat answers questions about your data and works the viewer for you. For that it needs a server that has a language model: a service on the internet, or a program on this computer, such as Strata, Ollama, LM Studio or llama.cpp.
ai-set-name = Name (optional)
ai-set-name-about = What you call this connection
ai-api-openai = OpenAI-compatible
ai-set-address = Address
ai-set-address-about = On this computer mostly http://localhost and a port, as http://localhost:11434/v1 for Ollama
ai-set-key = API key
ai-set-key-variable = The name of an environment variable that has it
ai-set-key-same = As it is
ai-set-key-none = None, if the server wants none
ai-keep-system = Keep it in the keyring of the system
ai-keep-settings = Keep it in the settings of the viewer
ai-keep-variable = Read it from an environment variable
ai-keep-settings-about = Whoever can read the settings file of the viewer can read it.
ai-set-model = Its name
ai-save =
    .hint = Keep the name of the connection
ai-connect = Connect
    .hint = Ask the server which models it has, and use it from then on
ai-disconnect = Disconnect
    .hint = Take the server and its key away. Chats stay
ai-data-here = What you write, and what the AI looks at in your files to answer it, stays on this computer, as far as the server keeps it.
ai-data-goes = What you write, and what the AI looks at in your files to answer it, is sent to {$host}.
ai-open-connection = Not encrypted: whoever is between here and there can read all of it, the key too. Use an address with https:// if there is one.
ai-files-title = Chats and files
ai-keep-chats = Keep chats
    .hint = To read them again and to go on with them. They are in the folder of the AI
ai-open-folder = Open the Folder of the AI
    .hint =
        {$folder}
        What it is to know, which tools it can use, tools of your own, and the chats
ai-rule-wrong = {$path}: "{$name}" has to be "default", "off", "ask" or "allow", and not {$v}
ai-nothing = nothing
ai-and-more = {$names} and {$n} more
ai-something = something
ai-does-guide = Read how {$kind} scripts are written
ai-does-write = Write the { $kind ->
            [timeseries] time series
            [kpi] KPI
            [highlights] highlights
            [analysis] analysis
           *[other] {$kind}
        } script {$name}
ai-does-python = Run Python: {$purpose}
ai-does-python-on = Run Python on {$of}: {$purpose}
ai-does-mark = Mark { $n ->
            [one] a time
           *[other] {$n} times
        } of {$of}: {$name}
ai-does-and-map = and show it on the map
ai-does-note-anew = Write {$file} in the knowledge base anew: all that is in it goes
ai-does-note-add = Add to {$file} in the knowledge base
ai-does-note = Write {$file} into the knowledge base
ai-does-look = Look at what is open
ai-does-find = Look for series called "{$query}"
ai-does-find-in = Look for series called "{$query}" in {$within}
ai-does-list = List the series
ai-does-list-in = List the series in {$within}
ai-does-describe = Read what is said of {$of}
ai-does-figures = Work out key figures of {$of}
ai-does-samples = Read samples of {$of}
ai-does-samples-from = Read samples of {$of} from {$from} to {$to}
ai-does-values-far = Read {$of} at some distances
ai-does-values-at = Read {$of} at {$t}
ai-does-values = Read {$of} at {$n} times
ai-does-scripts = See which scripts there are
ai-does-scripts-for = See which scripts there are for {$kind}
ai-does-script = Read the script {$script}
ai-does-found = Read what {$of} found
ai-does-see-plot = Look at a plot
ai-does-see = Look at what is shown
ai-does-note-read = Read {$file} in the knowledge base
ai-does-note-look = Look at the knowledge base
ai-does-tab = Open the tab {$tab}
ai-does-plot = Plot {$of}
ai-does-plot-together = Plot {$of} together
ai-does-unplot-all = Take all plots away
ai-does-unplot-plots = Take the plots {$plots} away
ai-does-unplot = Take {$of} off the plots
ai-does-arrange = Arrange the plot of {$of}
ai-does-time = Show the time from {$from} to {$to}
ai-does-time-all = Show all times
ai-does-select = Select {$of}
ai-does-run = Run {$script} on {$of}
ai-does-change = Change {$of}
ai-does-remove = Remove {$of}
ai-does-map = Show {$of} on the map
ai-does-off-map = Take {$of} off the map
ai-does-position = Take {$channels} as the position of {$of}
ai-does-forget = Forget the position of {$of}
ai-does-set = Set {$of}: {$set}
ai-set-one =
        { $what ->
            [alias] alias
            [unit] unit
            [show_in] shown in
            [colour] color
            [colour_by_value] colors
            [line] line
            [marks] marks
            [shift] shift
            [offset] offset
           *[scale] scale
        } {$v}
ai-set-reset = not moved
ai-page-open = a page
ai-page-of = page {$page}
ai-does-page =
        { $does ->
            [add] Add
            [open] Open
            [close] Close
            [rename] Rename
            [link] Link
            [unlink] Unlink
           *[other] Change
        } {$page}
ai-does-page-to =
        { $does ->
            [add] Add
            [open] Open
            [close] Close
            [rename] Rename
            [link] Link
            [unlink] Unlink
           *[other] Change
        } {$page} to {$name}
ai-does-table-as = Show a table as { $shown ->
            [table] table
            [bars] bars
            [donuts] donuts
           *[other] {$shown}
        }
ai-does-table = Change how a table is shown
ai-does-unpin = Take the pinned cursors off {$of}
ai-does-pin-at = Pin a cursor on {$of} at {$t}
ai-does-pin = Pin a cursor on {$of}
ai-does-decode = Decode {$of} with {$path}
ai-does-open = Open {$path}
ai-does-close = Close {$file}, with its plots and what was derived from it
ai-does-ask = Ask: {$question}
ai-python-lost = Python cannot be waited for: {$e}
