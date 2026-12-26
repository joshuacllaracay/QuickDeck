# Manual test checklist

Run `target\release\quickdeck.exe`. Note your pointer speed and volumes first.

**Result** says what was actually checked on 27 December 2026, on one Windows 11 laptop
(build 26300, 150% scaling, one USB mouse, a wireless USB headset). *Live* means the running app
was driven through Windows UI Automation and the outcome was read from Windows separately.
*Automated* means `cargo test` covers the logic with stand-ins. **To do** means nobody has tried it
on real hardware yet.

## 1. First launch and speed

| Step | Expected | Result |
| --- | --- | --- |
| Start QuickDeck for the first time | Panel opens; speed, scroll, button, repeat and volumes unchanged | Live |
| Click the tray icon | Panel opens beside the taskbar with both main sliders visible | Live, using the message Windows sends for a click |
| Click a preset | Windows speed changes at once | Live |
| Click Undo | Previous speed returns | Live |
| Drag the speed slider, then Undo | The whole drag is undone in one step | Automated. **To do** with a hand on the mouse |

## 2. Two mice

| Step | Expected | Result |
| --- | --- | --- |
| Connect two mice, open All devices | Two entries, one shared speed control | Automated. **To do** with two mice |
| Change speed in Windows Settings, reopen the panel | New value shown | Automated. **To do** through Settings |

## 3. Audio

| Step | Expected | Result |
| --- | --- | --- |
| Press the volume keys with the panel open | Slider follows | Live |
| Move the slider, press Mute, press Unmute | Volume and mute change independently | Live |
| Unplug a headset while dragging its slider | Speaker volume does not change | Automated. **To do** with a real unplug |
| Change the default device in Windows | Output row follows | Automated. **To do** |

## 4. Honest status

| Step | Expected | Result |
| --- | --- | --- |
| Turn off a paired Bluetooth device, Refresh | "Paired, not connected" | Automated. **To do**: none was paired |
| Turn it on, Refresh | "Connected" or "Active" | Automated. **To do** |
| Open a printer, camera or controller | Read-only text and a settings link, no fake controls | Automated for controls; camera listed live |
| Open Displays | Brightness only where Windows offers it | Live. Setting the built-in panel was accepted and read back |
| Look at the screen while changing brightness | The panel really dims | **To do**: needs eyes on the screen |

## 5. Persistence, keyboard and shutdown

| Step | Expected | Result |
| --- | --- | --- |
| Pin three items, reorder them, restart | Same pins in the same order | Live |
| Unplug a pinned device | It stays, marked unavailable, and recovers | Automated. **To do** |
| Tab through the panel; use arrows, Home, End | Visible focus; sliders move | Automated. **To do** by eye at 100% and 150% |
| Use screens with different scaling | Panel opens on the clicked screen at the right size | Placement automated. **To do** with two screens |
| Close and reopen the dashboard several times | It opens every time, title bar matching the theme | Live, five times and four theme switches |
| Close the panel and dashboard | Tray icon remains | Live |
| Choose Quit from the tray menu | Process and icon are gone | Live |

## 6. Other checks

| Step | Expected | Result |
| --- | --- | --- |
| Assign a shortcut another program owns | It is reported and left alone | Live |
| Give a preset a shortcut and press it | Speed changes with the panel closed | Live, with the dashboard open |
| Turn Start at sign-in on and off | Shortcut appears in the Startup folder, then goes | Live. **To do**: an actual sign-in |
| Leave the app idle | No CPU use | Live: 0.000 s over 5 s |
| Restart Explorer | Icon returns | **To do** |
| Sleep, resume, dock and undock | Lists refresh, nothing freezes | **To do** |
| Read the panel and dashboard with Narrator | Controls are named | Names checked live. **To do** by ear |
