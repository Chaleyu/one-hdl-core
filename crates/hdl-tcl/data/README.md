# Tcl and XDC command names

`commands.txt` is a projection of `resources/vivado/catalog-2024.2.json` from
[VS Code One HDL](https://github.com/Chaleyu/vscode-one-hdl/tree/4a7eaaf59dce9c1c126cd06e699928593147e263/resources/vivado).
The original [Gladtbam/vivado-completion snapshot](https://github.com/Gladtbam/vivado-completion/tree/1224c83da6ad637d162188741cea26070bab4581)
is MIT licensed. See [the notice](LICENSE.Gladtbam-MIT). The packaging script
includes the notice with the server.

Sort the catalog's commands by name. Write one space-separated row per command
with the name, `xdc` if its categories include XDC (otherwise `tcl`), then
unique argument flags in catalog order. The Tcl view uses all rows. The XDC
view uses the tagged subset. No help bodies or translations are included.
This snapshot does not track the version of Vivado installed on the host.
