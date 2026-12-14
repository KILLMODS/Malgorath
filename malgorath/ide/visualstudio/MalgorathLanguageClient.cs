using System;
using System.Collections.Generic;
using System.ComponentModel.Composition;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.VisualStudio.LanguageServer.Client;
using Microsoft.VisualStudio.Threading;
using Microsoft.VisualStudio.Utilities;

namespace Malgorath.VisualStudio
{
    public static class MalgorathContentTypeDefinitions
    {
        [Export]
        [Name("malgorath")]
        [BaseDefinition(CodeRemoteContentDefinition.CodeRemoteContentTypeName)]
        internal static ContentTypeDefinition MalgorathContentTypeDefinition = null!;

        [Export]
        [FileExtension(".mlg")]
        [ContentType("malgorath")]
        internal static FileExtensionToContentTypeDefinition MalgorathFileExtensionDefinition = null!;
    }

    [ContentType("malgorath")]
    [Export(typeof(ILanguageClient))]
    public class MalgorathLanguageClient : ILanguageClient
    {
        public string Name => "Malgorath v3.1 Языковой сервер (LSP)";
        public IEnumerable<string>? ConfigurationSections => new[] { "malgorath" };
        public object? InitializationOptions => null;
        public IEnumerable<string> FilesToWatch => new[] { "**/*.mlg" };
        public bool ShowNotificationOnInitializeFailed => true;

        public event AsyncEventHandler<EventArgs>? StartAsync;
        public event AsyncEventHandler<EventArgs>? StopAsync;

        public async Task<Connection?> ActivateAsync(CancellationToken token)
        {
            await Task.Yield();
            string lspExe = ResolveMalgorathBinary("malgorath-lsp.exe", "malgo-raf.exe", out string args);

            var info = new ProcessStartInfo
            {
                FileName = lspExe,
                Arguments = args,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                UseShellExecute = false,
                CreateNoWindow = true
            };

            try
            {
                var process = new Process { StartInfo = info };
                if (process.Start())
                {
                    return new Connection(process.StandardOutput.BaseStream, process.StandardInput.BaseStream);
                }
            }
            catch
            {
                return null;
            }
            return null;
        }

        public async Task OnLoadedAsync()
        {
            if (StartAsync != null)
            {
                await StartAsync.InvokeAsync(this, EventArgs.Empty);
            }
        }

        public Task OnServerInitializedAsync() => Task.CompletedTask;

        public Task<InitializationFailureContext?> OnServerInitializeFailedAsync(ILanguageClientInitializationInfo initializationState)
        {
            var context = new InitializationFailureContext
            {
                FailureMessage = "Сервер malgorath-lsp.exe не найден. Запустите install.bat в корне Malgorath или добавьте папку bin в PATH."
            };
            return Task.FromResult<InitializationFailureContext?>(context);
        }

        private static string ResolveMalgorathBinary(string lspName, string fallbackCompiler, out string arguments)
        {
            var dirs = new List<string>
            {
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Malgorath", "bin"),
                @"C:\Malgorath\bin",
                @"D:\Malgorath\bin",
                Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".cargo", "bin")
            };
            string pathEnv = Environment.GetEnvironmentVariable("PATH") ?? string.Empty;
            dirs.AddRange(pathEnv.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries));

            foreach (string d in dirs)
            {
                if (string.IsNullOrWhiteSpace(d)) continue;
                string cand = Path.Combine(d.Trim(), lspName);
                if (File.Exists(cand))
                {
                    arguments = string.Empty;
                    return cand;
                }
            }
            foreach (string d in dirs)
            {
                if (string.IsNullOrWhiteSpace(d)) continue;
                string cand = Path.Combine(d.Trim(), fallbackCompiler);
                if (File.Exists(cand))
                {
                    arguments = "--lsp";
                    return cand;
                }
            }
            arguments = string.Empty;
            return lspName;
        }
    }
}
