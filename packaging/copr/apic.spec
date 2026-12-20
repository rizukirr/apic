Name:           apic-cli
Version:        1.4.0
Release:        1%{?dist}
Summary:        Git-friendly API contracts, CLI (prebuilt)
License:        GPL-3.0-only
URL:            https://github.com/rizukirr/apic
ExclusiveArch:  x86_64 aarch64

Provides:       apic = %{version}-%{release}

# Prebuilt binaries: no compilation, so no -debuginfo subpackage.
%global debug_package %{nil}

%global _rel https://github.com/rizukirr/apic/releases/download/v%{version}
Source0:        %{_rel}/apic-v%{version}-x86_64-unknown-linux-gnu.tar.gz
Source1:        %{_rel}/apic-gui-v%{version}-x86_64-unknown-linux-gnu.tar.gz
Source2:        %{_rel}/apic-v%{version}-aarch64-unknown-linux-gnu.tar.gz
Source3:        %{_rel}/apic-gui-v%{version}-aarch64-unknown-linux-gnu.tar.gz
Source4:        https://raw.githubusercontent.com/rizukirr/apic/v%{version}/LICENSE

%description
apic stores API contracts as plain JSON in your repository, diffable and
reviewable like code. This package provides the apic command-line / terminal UI.

%package -n apic-gui
Summary:        Git-friendly API contracts, desktop GUI (prebuilt)
Requires:       hicolor-icon-theme
Requires:       fontconfig
Requires:       freetype
Requires:       libxkbcommon
Requires:       libwayland-client
Requires:       mesa-libGL
Recommends:     xdg-desktop-portal

%description -n apic-gui
A styled desktop GUI for apic projects, sharing the same contract engine as the
CLI. Open a project folder to browse, edit, or repair contracts.

%prep
# Nothing: the sources are flat prebuilt tarballs, extracted in %%install.

%install
rm -rf %{buildroot}
cd %{_builddir}
%ifarch x86_64
tar xf %{SOURCE0}
tar xf %{SOURCE1}
%endif
%ifarch aarch64
tar xf %{SOURCE2}
tar xf %{SOURCE3}
%endif
install -Dm0755 apic     %{buildroot}%{_bindir}/apic
install -Dm0755 apic-gui %{buildroot}%{_bindir}/apic-gui
install -Dm0644 apic-gui.desktop %{buildroot}%{_datadir}/applications/apic-gui.desktop
install -Dm0644 icon.png %{buildroot}%{_datadir}/icons/hicolor/256x256/apps/apic-gui.png
cp -p %{SOURCE4} %{_builddir}/LICENSE

%files
%license LICENSE
%{_bindir}/apic

%files -n apic-gui
%license LICENSE
%{_bindir}/apic-gui
%{_datadir}/applications/apic-gui.desktop
%{_datadir}/icons/hicolor/256x256/apps/apic-gui.png

%changelog
* Sun Dec 20 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.4.0-1
- Desktop app release: the GUI follows the system light or dark setting on
  Linux, and the theme button goes round system, light and dark. The CLI and
  the contract format are unchanged.

* Thu Dec 17 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.3.0-1
- Protocols release: GraphQL, WebSocket and gRPC contracts, and
  apic convert --bruno to import Bruno collections. Fixes from a review of
  the whole app: redirect headers, reply limits, symlinks, lost GUI edits
  and slow large JSON replies.

* Mon Nov 30 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.2.1-1
- Agent skill release: the skill apic skill prints and installs now sets
  up the project template first and lists production-ready contract checks.
  The CLI, the GUI and the contract format are unchanged.

* Mon Nov 23 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.2.0-1
- Import and export release: apic convert --openapi reads OpenAPI 3.0, 3.1
  and Swagger 2.0 specs, and apic export writes contracts as a Postman
  collection or an OpenAPI document. The GUI gains Import and Export
  submenus. The contract format is unchanged.

* Sun Nov 15 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.1.0-1
- CLI release for scripts, CI and AI coding agents: --json on every command,
  exit codes that tell failures apart, apic check against a live server,
  apic send --dry-run with secrets redacted, and an agent skill with apic skill
  and apic docs. The GUI and the contract format are unchanged.

* Sun Nov 08 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 1.0.0-1
- First stable release. The GUI adds sending with environments, pull, merge
  and delete from the branch menu, a merge conflict popup and a git log panel
  with a commit graph, filters and revert. The CLI moves to curl-style create
  and edit and gains apic send. Licensed under GPL-3.0-only.

* Thu Aug 27 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.5.1-1
- Packaging release. The desktop GUI moves back to eframe/egui 0.35 and the
  minimum supported Rust version drops to 1.92, so the GUI builds on the current
  Ubuntu LTS. The git panel now opens a changed contract on its field list, with
  git's raw diff behind a toggle. The CLI and the contract format are unchanged.

* Wed Aug 26 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.5.0-1
- Feature release. The desktop GUI gains a git panel with status, staging,
  commit, branch switching and creation and deletion, and merge conflict
  resolution. The CLI and the contract format are unchanged.

* Thu Jul 30 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.4.1-1
- Maintenance release. The desktop GUI moves to eframe/egui 0.35, dependencies
  are refreshed across the workspace, and the minimum supported Rust version is
  now 1.97. No contract format changes.

* Mon Jul 06 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.4.0-1
- Update to apic 0.4.0.

* Tue Jun 30 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.6-1
- Windows: apic-gui ships as an MSI (Start menu shortcut + uninstaller) and uses
  the wgpu renderer so it launches without an OpenGL driver. (No Linux change.)

* Wed Jun 24 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.5-1
- Update to apic 0.3.5.

* Mon Jun 22 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.4-1
- Update to apic 0.3.4.

* Sun Jun 21 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.3-1
- Update to apic 0.3.3.

* Sat Jun 20 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.2-1
- Update to apic 0.3.2.

* Fri Jun 19 2026 Rizki Rakasiwi <rizkirr.xyz@gmail.com> - 0.3.1-1
- Initial COPR packaging: prebuilt apic-cli and apic-gui.
