# Code signing (Windows Smart App Control)

Windows Smart App Control and SmartScreen block programs without a trusted
signature. Only a real code signing certificate fixes that. For open source
projects the **SignPath Foundation** gives one for free.

## What is already in the repository

- `installer/tabterm.iss`: the Inno Setup installer (per user, no administrator).
- `.github/workflows/build.yml`: builds the exe, the installer and the zip. The
  signing steps run only when the repository variable `SIGNPATH_ORGANIZATION_ID`
  exists, so the build works before signing is set up.
- A "Code signing policy" section in `README.md` (SignPath Foundation asks for it).

## What the project owner does once

1. Apply at <https://signpath.org/apply> (SignPath Foundation, free for open
   source). Needs: a public repository, an OSI licence (MIT OR Apache-2.0 is fine),
   at least one release, and the policy text in the README.
2. After approval, in SignPath create the project with slug `tabterm`, the signing
   policy `release-signing`, and two artifact configurations:

   `exe`
   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="tabterm.exe">
         <authenticode-sign/>
       </pe-file>
     </zip-file>
   </artifact-configuration>
   ```

   `installer`
   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="tabterm-*-windows-x64-setup.exe">
         <authenticode-sign/>
       </pe-file>
     </zip-file>
   </artifact-configuration>
   ```
3. Link the GitHub repository as a trusted build system in SignPath.
4. In GitHub: Settings > Secrets and variables > Actions:
   - variable `SIGNPATH_ORGANIZATION_ID` (the organization id of SignPath),
   - secret `SIGNPATH_API_TOKEN` (an API token of a SignPath user that may submit).
5. Push a `v*` tag. The release then holds the signed installer and a zip with
   the signed exe.

Until the certificate exists, Windows will still warn about the unsigned files.
The installer is still useful: it puts tabterm in the Start menu and adds an
uninstaller.
