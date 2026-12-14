import * as vscode from 'vscode';
import * as fs from 'fs';
import * as path from 'path';
import * as os from 'os';
import { execSync } from 'child_process';
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind
} from 'vscode-languageclient/node';

let client: LanguageClient | undefined;
let outputChannel: vscode.OutputChannel;
let statusLangItem: vscode.StatusBarItem;
let statusRunItem: vscode.StatusBarItem;
let statusLspItem: vscode.StatusBarItem;

const STDLIB_DOCS: Record<string, { sig: string; doc: string }[]> = {
  Algebra: [
    { sig: 'fact(n)', doc: 'Факториал n!' },
    { sig: 'gcd(a, b)', doc: 'Наибольший общий делитель' },
    { sig: 'lcm(a, b)', doc: 'Наименьшее общее кратное' },
    { sig: 'is_prime(n)', doc: 'Проверка числа на простоту' },
    { sig: 'factorize(n)', doc: 'Разложение на простые множители' },
    { sig: 'solve_linear(A, b)', doc: 'Решение СЛАУ A*x = b' },
    { sig: 'solve_quadratic(a, b, c)', doc: 'Квадратное уравнение' },
    { sig: 'mat_det(A)', doc: 'Определитель матрицы' },
    { sig: 'mat_inv(A)', doc: 'Обратная матрица' },
    { sig: 'mat_rank(A)', doc: 'Ранг матрицы' },
    { sig: 'mean(arr)', doc: 'Среднее арифметическое' },
    { sig: 'median(arr)', doc: 'Медиана выборки' },
    { sig: 'frac_add(a, b)', doc: 'Сложение дробей [num, den]' },
    { sig: 'big_mul(a, b)', doc: 'Умножение больших целых чисел (string)' }
  ],
  Geometry: [
    { sig: 'distance2d(p1, p2)', doc: 'Расстояние между 2D-точками' },
    { sig: 'distance3d(p1, p2)', doc: 'Расстояние между 3D-точками' },
    { sig: 'polygon_area(points)', doc: 'Площадь многоугольника' },
    { sig: 'point_in_polygon(pt, poly)', doc: 'Принадлежность точки многоугольнику' },
    { sig: 'convex_hull(points)', doc: 'Выпуклая оболочка (2D)' },
    { sig: 'intersect_segments(a, b, c, d)', doc: 'Пересечение отрезков' },
    { sig: 'rotate2d(p, angle)', doc: 'Поворот точки на угол (рад)' }
  ],
  Calculus: [
    { sig: 'diff(fn, x, h)', doc: 'Численная производная' },
    { sig: 'integrate(fn, a, b, steps, method)', doc: 'Определённый интеграл' },
    { sig: 'poly_eval(coeffs, x)', doc: 'Значение полинома' },
    { sig: 'poly_roots(coeffs)', doc: 'Корни полинома' },
    { sig: 'solve_ode(fn, x0, y0, x_end, steps, method)', doc: 'Решение ОДУ' }
  ],
  Complex: [
    { sig: 'new(re, im)', doc: 'Комплексное число re + im*i' },
    { sig: 'modulus(z)', doc: 'Модуль |z|' },
    { sig: 'fft(signal)', doc: 'Быстрое преобразование Фурье' }
  ],
  System: [
    { sig: 'echo(args...)', doc: 'Вывод в консоль без перевода строки' },
    { sig: 'echoln(args...)', doc: 'Вывод строки в консоль' },
    { sig: 'input([prompt])', doc: 'Ввод строки пользователем с консоли' },
    { sig: 'input_int([prompt, retry])', doc: 'Ввод целого числа' },
    { sig: 'input_double([prompt, retry])', doc: 'Ввод вещественного числа' },
    { sig: 'input_bool([prompt, retry])', doc: 'Ввод да/нет (true/false)' },
    { sig: 'format(tpl, args...)', doc: 'Форматирование строки с {}' },
    { sig: 'args()', doc: 'Аргументы командной строки' },
    { sig: 'exit(code)', doc: 'Завершение программы с кодом' }
  ],
  Time: [
    { sig: 'sleep(seconds)', doc: 'Пауза выполнения в секундах (допускаются дробные)' },
    { sig: 'now()', doc: 'Текущее время в секундах (double)' },
    { sig: 'now_ms()', doc: 'Текущее время в миллисекундах (int)' },
    { sig: 'elapsed(start)', doc: 'Сколько секунд прошло с момента start' },
    { sig: 'start_stopwatch()', doc: 'Запуск секундомера (возвращает id)' },
    { sig: 'elapsed_stopwatch(id)', doc: 'Текущее время секундомера' },
    { sig: 'stop_stopwatch(id)', doc: 'Остановить секундомер' },
    { sig: 'local_datetime()', doc: 'Локальные дата и время (нужен Win@1.0)' },
    { sig: 'date()', doc: 'Локальная дата YYYY-MM-DD (нужен Win@1.0)' },
    { sig: 'local_info()', doc: 'Полная информация о дате и времени (нужен Win@1.0)' },
    { sig: 'add_days(ts, days)', doc: 'Прибавить дни к отметке времени' }
  ],
  OS: [
    { sig: 'is_admin()', doc: 'Проверка прав администратора [root]' },
    { sig: 'start(script_path)', doc: 'Запустить другой скрипт .mlg [root]' },
    { sig: 'run(program, [args, wait])', doc: 'Запустить программу [root]' },
    { sig: 'exec(program, [args])', doc: 'Выполнить программу и получить код [root]' },
    { sig: 'download(url, dest, [max_bytes])', doc: 'Скачать файл по URL [root]' },
    { sig: 'process_list()', doc: 'Список процессов ОС [root]' },
    { sig: 'kill_process(pid, confirm)', doc: 'Завершить процесс (нужно confirm=true) [root]' },
    { sig: 'set_audit_log(path)', doc: 'Включить журнал действий OS в файл [root]' }
  ],
  File: [
    { sig: 'open(path, mode)', doc: 'Открыть файл ("read", "write", "append", "read_write", "create_new")' },
    { sig: 'close(handle)', doc: 'Закрыть файловый дескриптор' },
    { sig: 'read_all_text(path)', doc: 'Прочитать весь файл строкой' },
    { sig: 'read_lines(path)', doc: 'Прочитать файл массивом строк' },
    { sig: 'write_text(handle, text)', doc: 'Записать строку' },
    { sig: 'walk_dir(path)', doc: 'Рекурсивный обход каталога' },
    { sig: 'temp_file(prefix)', doc: 'Создать временный файл' },
    { sig: 'stat(path)', doc: 'Свойства, время и права файла' },
    { sig: 'patch_bytes(path, offset, bytes)', doc: 'Правка по смещению с копией .bak' },
    { sig: 'read_header(path)', doc: 'Разбор заголовков PE/ELF/ZIP/PNG' }
  ],
  Path: [
    { sig: 'join(a, b)', doc: 'Соединить пути' },
    { sig: 'parent(path)', doc: 'Родительский каталог' },
    { sig: 'normalize(path)', doc: 'Нормализовать путь' }
  ],
  Win: [
    { sig: 'os_info()', doc: 'Информация об ОС и разрядности' },
    { sig: 'hardware_specs()', doc: 'Процессор, память, диски, ОС' },
    { sig: 'process_list()', doc: 'Список процессов (чтение)' },
    { sig: 'uptime()', doc: 'Время работы ОС в секундах' }
  ]
};
STDLIB_DOCS.Win32 = STDLIB_DOCS.Win;
STDLIB_DOCS.Win64 = STDLIB_DOCS.Win;

function executableName(base: string): string {
  return process.platform === 'win32' ? `${base}.exe` : base;
}

function logLine(msg: string): void {
  if (outputChannel) {
    const ts = new Date().toISOString().slice(11, 19);
    outputChannel.appendLine(`[${ts}] ${msg}`);
  }
}

function isOnPath(binName: string): string | undefined {
  const pathEnv = process.env.PATH || '';
  const sep = process.platform === 'win32' ? ';' : ':';
  for (const dir of pathEnv.split(sep)) {
    if (!dir) continue;
    const candidate = path.join(dir.trim(), binName);
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  try {
    const cmd = process.platform === 'win32' ? `where "${binName}"` : `which "${binName}"`;
    const out = execSync(cmd, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] })
      .split(/\r?\n/)[0]
      .trim();
    if (out && fs.existsSync(out)) {
      return out;
    }
  } catch {
    // не найдено в PATH
  }
  return undefined;
}

/**
 * Порядок поиска бинарников:
 * 1) Настройки пользователя (executablePath / compilerPath / lspPath)
 * 2) Системный PATH
 * 3) Стандартные каталоги установки Malgorath
 */
function resolveBinary(settingsValues: string[], baseNames: string[]): string | undefined {
  for (const raw of settingsValues) {
    const trimmed = raw.trim();
    if (!trimmed) continue;
    if (path.isAbsolute(trimmed)) {
      if (fs.existsSync(trimmed)) return trimmed;
    } else {
      const fromPath = isOnPath(trimmed) || isOnPath(executableName(trimmed));
      if (fromPath) return fromPath;
    }
  }

  for (const base of baseNames) {
    const inPath = isOnPath(executableName(base));
    if (inPath) return inPath;
  }

  const installDirs: string[] = [];
  if (process.platform === 'win32') {
    const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
    installDirs.push(
      path.join(localAppData, 'Malgorath', 'bin'),
      'C:\\Malgorath\\bin',
      'D:\\Malgorath\\bin',
      path.join(os.homedir(), '.cargo', 'bin')
    );
  } else {
    installDirs.push(
      path.join(os.homedir(), '.local', 'share', 'malgorath', 'bin'),
      path.join(os.homedir(), '.local', 'bin'),
      path.join(os.homedir(), '.cargo', 'bin'),
      '/usr/local/bin',
      '/usr/bin'
    );
  }

  for (const dir of installDirs) {
    for (const base of baseNames) {
      const full = path.join(dir, executableName(base));
      if (fs.existsSync(full)) return full;
    }
  }

  return undefined;
}

function getCompilerBinary(): string | undefined {
  const cfg = vscode.workspace.getConfiguration('malgorath');
  return resolveBinary(
    [cfg.get<string>('executablePath', ''), cfg.get<string>('compilerPath', '')],
    ['malgo-raf', 'mlg']
  );
}

function showMissingCompilerError(): void {
  const msg =
    'Не найден компилятор malgo-raf. Укажите путь в настройках или запустите установщик Malgorath.';
  logLine(`ОШИБКА: ${msg}`);
  outputChannel.show(true);
  vscode.window
    .showErrorMessage(msg, 'Открыть настройки', 'Открыть инструкцию')
    .then((choice) => {
      if (choice === 'Открыть настройки') {
        vscode.commands.executeCommand('workbench.action.openSettings', 'malgorath');
      } else if (choice === 'Открыть инструкцию') {
        vscode.commands.executeCommand('malgorath.openInstallGuide');
      }
    });
}

function quoteForShell(value: string, shellPath: string): string {
  const base = path.basename(shellPath || '').toLowerCase();
  if (base.includes('powershell') || base.includes('pwsh')) {
    return `'${value.replace(/'/g, "''")}'`;
  }
  return `"${value.replace(/"/g, '\\"')}"`;
}

function runProgramInTerminal(filePath: string, title: string, extraArgs: string[]): boolean {
  const compiler = getCompilerBinary();
  if (!compiler) {
    showMissingCompilerError();
    return false;
  }

  const fileDir = path.dirname(filePath);
  const cfg = vscode.workspace.getConfiguration('malgorath');
  const targetArch = cfg.get<string>('targetArch', 'auto');
  const fullArgs = [filePath];
  if (targetArch && targetArch !== 'auto') {
    fullArgs.push(`--target-arch=${targetArch}`);
  }
  fullArgs.push(...extraArgs);

  const shellPath = vscode.env.shell || '';
  const shellBase = path.basename(shellPath).toLowerCase();
  const isPwsh = shellBase.includes('powershell') || shellBase.includes('pwsh');
  const quotedExe = quoteForShell(compiler, shellPath);
  const quotedArgs = fullArgs.map((a) => quoteForShell(a, shellPath)).join(' ');
  const commandText = isPwsh ? `& ${quotedExe} ${quotedArgs}` : `${quotedExe} ${quotedArgs}`;

  logLine(`Запуск в терминале: ${commandText} (cwd: ${fileDir})`);

  const terminal = vscode.window.createTerminal({
    name: title,
    cwd: fileDir
  });
  terminal.show(true);
  terminal.sendText(commandText, true);
  return true;
}

async function openInstallGuide(context: vscode.ExtensionContext): Promise<void> {
  const candidates = [
    path.join(context.extensionPath, '..', '..', 'README.md'),
    path.join(context.extensionPath, '..', '..', 'docs', 'MANUAL_RU.md'),
    path.join(context.extensionPath, 'README.md')
  ];
  for (const file of candidates) {
    if (fs.existsSync(file)) {
      const doc = await vscode.workspace.openTextDocument(vscode.Uri.file(file));
      await vscode.window.showTextDocument(doc, { preview: false });
      return;
    }
  }
  const untitled = await vscode.workspace.openTextDocument({
    language: 'markdown',
    content: [
      '# Установка Malgorath v3.1',
      '',
      '1. Запустите `install.bat` в корне проекта на Windows (или `./install.sh` на Linux/macOS).',
      '2. Перезапустите VS Code и проверьте среду командой `malgo-raf --doctor`.',
      '3. Если бинарник в нестандартной папке, задайте `malgorath.executablePath` в настройках VS Code.'
    ].join('\n')
  });
  await vscode.window.showTextDocument(untitled, { preview: false });
}

class MalgorathTaskProvider implements vscode.TaskProvider {
  provideTasks(): vscode.Task[] {
    const compiler = getCompilerBinary();
    if (!compiler) {
      return [];
    }
    const editor = vscode.window.activeTextEditor;
    const file =
      editor && editor.document.languageId === 'malgorath' ? editor.document.fileName : '${file}';
    const cwd =
      editor && editor.document.languageId === 'malgorath'
        ? path.dirname(editor.document.fileName)
        : '${fileDirname}';

    const defs: { action: string; label: string; args: string[]; group?: vscode.TaskGroup }[] = [
      { action: 'run', label: 'Malgorath: Запустить программу', args: [file] },
      {
        action: 'check',
        label: 'Malgorath: Проверить синтаксис и типы',
        args: [file, '--check'],
        group: vscode.TaskGroup.Test
      },
      {
        action: 'cost-report',
        label: 'Malgorath: Отчёт стоимости ~cost',
        args: [file, '--cost-report']
      },
      {
        action: 'build-exe',
        label: 'Malgorath: Собрать EXE',
        args: [file, '--emit=exe'],
        group: vscode.TaskGroup.Build
      },
      {
        action: 'build-bytecode',
        label: 'Malgorath: Собрать байткод .mlgb',
        args: [file, '--emit=bytecode'],
        group: vscode.TaskGroup.Build
      }
    ];
    return defs.map((d) => {
      const task = new vscode.Task(
        { type: 'malgorath', action: d.action, file },
        vscode.TaskScope.Workspace,
        d.label,
        'malgorath',
        new vscode.ProcessExecution(compiler, d.args, { cwd })
      );
      if (d.group) {
        task.group = d.group;
      }
      return task;
    });
  }

  resolveTask(task: vscode.Task): vscode.Task | undefined {
    return task;
  }
}

class MalgorathDebugConfigurationProvider implements vscode.DebugConfigurationProvider {
  resolveDebugConfiguration(
    folder: vscode.WorkspaceFolder | undefined,
    config: vscode.DebugConfiguration
  ): vscode.ProviderResult<vscode.DebugConfiguration> {
    if (!config.type && !config.request && !config.name) {
      const editor = vscode.window.activeTextEditor;
      if (editor && editor.document.languageId === 'malgorath') {
        config.type = 'malgorath';
        config.name = 'Malgorath: Отладка текущего файла';
        config.request = 'launch';
        config.program = editor.document.fileName;
        config.cwd = path.dirname(editor.document.fileName);
        config.stopOnEntry = false;
      }
    }

    if (!config.program) {
      const editor = vscode.window.activeTextEditor;
      if (editor && editor.document.languageId === 'malgorath') {
        config.program = editor.document.fileName;
      }
    }

    if (!config.program) {
      vscode.window.showErrorMessage('Откройте файл .mlg перед запуском отладки.');
      return undefined;
    }

    if (!config.cwd) {
      config.cwd =
        path.dirname(String(config.program)) || (folder ? folder.uri.fsPath : process.cwd());
    }

    if (!getCompilerBinary()) {
      showMissingCompilerError();
      return undefined;
    }

    return config;
  }
}

class MalgorathDebugAdapterFactory implements vscode.DebugAdapterDescriptorFactory {
  createDebugAdapterDescriptor(
    session: vscode.DebugSession
  ): vscode.ProviderResult<vscode.DebugAdapterDescriptor> {
    const compiler = getCompilerBinary();
    if (!compiler) {
      showMissingCompilerError();
      return undefined;
    }
    const cwd =
      typeof session.configuration.cwd === 'string' && session.configuration.cwd.length > 0
        ? session.configuration.cwd
        : session.workspaceFolder?.uri.fsPath;
    logLine(`Запуск адаптера отладки DAP: "${compiler}" --dap (cwd: ${cwd || '-'})`);
    return new vscode.DebugAdapterExecutable(compiler, ['--dap'], cwd ? { cwd } : undefined);
  }
}

class MalgorathDebugTrackerFactory implements vscode.DebugAdapterTrackerFactory {
  createDebugAdapterTracker(session: vscode.DebugSession): vscode.ProviderResult<vscode.DebugAdapterTracker> {
    let adapterResponded = false;
    let fallbackTriggered = false;
    const programPath =
      typeof session.configuration.program === 'string' ? session.configuration.program : '';

    const watchdog = setTimeout(() => {
      if (!adapterResponded && !fallbackTriggered) {
        fallbackTriggered = true;
        logLine(
          'ПРЕДУПРЕЖДЕНИЕ: Отладчик DAP не ответил за 3 секунды. Запускаю программу напрямую в терминале.'
        );
        outputChannel.show(true);
        void vscode.debug.stopDebugging(session);
        if (programPath) {
          runProgramInTerminal(programPath, 'Malgorath: Запуск (резерв)', []);
        }
      }
    }, 3000);

    return {
      onDidSendMessage: (message: { type?: string; event?: string; success?: boolean; message?: string }) => {
        if (
          message &&
          (message.type === 'response' ||
            (message.type === 'event' &&
              ['initialized', 'output', 'stopped', 'terminated', 'exited'].includes(
                message.event || ''
              )))
        ) {
          adapterResponded = true;
          clearTimeout(watchdog);
        }
        if (message && message.type === 'response' && message.success === false) {
          logLine(`Ошибка отладчика DAP: ${message.message || JSON.stringify(message)}`);
          outputChannel.show(true);
        }
      },
      onError: (error: Error) => {
        clearTimeout(watchdog);
        logLine(`Сбой адаптера DAP: ${error.message}`);
        outputChannel.show(true);
        vscode.window.showErrorMessage(`Ошибка запуска отладчика: ${error.message}`);
      },
      onExit: (code: number | undefined, signal: string | undefined) => {
        clearTimeout(watchdog);
        if (code && code !== 0) {
          logLine(`Процесс отладчика завершился с кодом ${code} (сигнал: ${signal || '-'})`);
          outputChannel.show(true);
        }
      }
    };
  }
}

export function activate(context: vscode.ExtensionContext): void {
  outputChannel = vscode.window.createOutputChannel('Malgorath');
  const cfg = vscode.workspace.getConfiguration('malgorath');
  const lspSetting = cfg.get<string>('lspPath', '');

  const resolvedCompiler = getCompilerBinary();
  const resolvedLsp = resolveBinary([lspSetting], ['malgorath-lsp']);
  logLine(`Активация Malgorath v3.1. Компилятор: ${resolvedCompiler || 'не найден'}, LSP: ${resolvedLsp || 'не найден'}`);

  statusLangItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
  statusLangItem.text = '$(flame) Malgorath v3.1';
  statusLangItem.tooltip = 'Активный язык: Malgorath v3.1';
  statusLangItem.show();

  statusRunItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 99);
  statusRunItem.text = '$(play) Запуск';
  statusRunItem.tooltip = 'Запустить текущий файл Malgorath в терминале (Ctrl+F5)';
  statusRunItem.command = 'malgorath.runFile';
  statusRunItem.show();

  statusLspItem = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 98);
  statusLspItem.show();

  const startLsp = (): void => {
    let serverOptions: ServerOptions | undefined;
    if (resolvedLsp) {
      serverOptions = {
        run: { command: resolvedLsp, args: [], transport: TransportKind.stdio },
        debug: { command: resolvedLsp, args: [], transport: TransportKind.stdio }
      };
    } else if (resolvedCompiler) {
      serverOptions = {
        run: { command: resolvedCompiler, args: ['--lsp'], transport: TransportKind.stdio },
        debug: { command: resolvedCompiler, args: ['--lsp'], transport: TransportKind.stdio }
      };
    }

    if (!serverOptions) {
      statusLspItem.text = '$(warning) LSP: не найден';
      statusLspItem.tooltip = 'Языковой сервер malgorath-lsp не найден';
      logLine('LSP-сервер malgorath-lsp не найден.');
      vscode.window
        .showWarningMessage(
          'Сервер языка malgorath-lsp не найден. Проверьте PATH или укажите путь в настройках.',
          'Открыть настройки',
          'Открыть инструкцию'
        )
        .then((sel) => {
          if (sel === 'Открыть настройки') {
            vscode.commands.executeCommand('workbench.action.openSettings', 'malgorath');
          } else if (sel === 'Открыть инструкцию') {
            vscode.commands.executeCommand('malgorath.openInstallGuide');
          }
        });
      return;
    }

    const clientOptions: LanguageClientOptions = {
      documentSelector: [{ scheme: 'file', language: 'malgorath' }],
      outputChannel,
      synchronize: {
        fileEvents: vscode.workspace.createFileSystemWatcher('**/*.mlg')
      }
    };

    client = new LanguageClient(
      'malgorathLsp',
      'Malgorath LSP v3.1',
      serverOptions,
      clientOptions
    );

    statusLspItem.text = '$(sync~spin) LSP: запуск';
    client.start().then(
      () => {
        statusLspItem.text = '$(check) LSP: активен';
        statusLspItem.tooltip = 'Языковой сервер Malgorath v3.1 подключён';
      },
      (err: unknown) => {
        statusLspItem.text = '$(error) LSP: ошибка';
        logLine(`Ошибка запуска LSP: ${String(err)}`);
        vscode.window
          .showWarningMessage(
            'Не удалось запустить сервер malgorath-lsp. Проверьте окно Output (Malgorath).',
            'Открыть настройки'
          )
          .then((sel) => {
            if (sel === 'Открыть настройки') {
              vscode.commands.executeCommand('workbench.action.openSettings', 'malgorath');
            }
          });
      }
    );
  };

  startLsp();

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    'malgorath',
    {
      provideCompletionItems(document: vscode.TextDocument, position: vscode.Position) {
        const linePrefix = document.lineAt(position).text.slice(0, position.character);
        const modMatch = linePrefix.match(
          /(Algebra|Geometry|Calculus|Complex|SystemCore|System|File|Path|Time|OS|Win|Win32|Win64)(->>|\.)$/
        );
        if (modMatch) {
          const modName = modMatch[1];
          const entries = STDLIB_DOCS[modName] || [];
          return entries.map((e) => {
            const ci = new vscode.CompletionItem(
              e.sig.split('(')[0],
              vscode.CompletionItemKind.Method
            );
            ci.detail = `${modName}${modMatch[2]}${e.sig}`;
            ci.documentation = e.doc;
            return ci;
          });
        }
        return [];
      }
    },
    '>',
    '.'
  );

  const runAction = async (title: string, extraArgs: string[]): Promise<void> => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) {
      vscode.window.showInformationMessage('Откройте файл .mlg для выполнения команды.');
      return;
    }
    await editor.document.save();
    runProgramInTerminal(editor.document.fileName, title, extraArgs);
  };

  const runCmd = vscode.commands.registerCommand('malgorath.runFile', () =>
    runAction('Malgorath: Запуск', [])
  );

  const debugCmd = vscode.commands.registerCommand('malgorath.debugFile', async () => {
    const editor = vscode.window.activeTextEditor;
    if (!editor) {
      vscode.window.showInformationMessage('Откройте файл .mlg для запуска отладки.');
      return;
    }
    if (!getCompilerBinary()) {
      showMissingCompilerError();
      return;
    }
    await editor.document.save();
    const folder = vscode.workspace.getWorkspaceFolder(editor.document.uri);
    const started = await vscode.debug.startDebugging(folder, {
      type: 'malgorath',
      request: 'launch',
      name: 'Malgorath: Отладка файла',
      program: editor.document.fileName,
      cwd: path.dirname(editor.document.fileName),
      stopOnEntry: false,
      args: []
    });
    if (!started) {
      logLine('Не удалось стартовать сессию отладки, запускаю программу напрямую в терминале.');
      outputChannel.show(true);
      runProgramInTerminal(editor.document.fileName, 'Malgorath: Запуск', []);
    }
  });

  const checkCmd = vscode.commands.registerCommand('malgorath.checkFile', () =>
    runAction('Malgorath: Проверка', ['--check'])
  );

  const costCmd = vscode.commands.registerCommand('malgorath.costReport', () =>
    runAction('Malgorath: Отчёт стоимости', ['--cost-report'])
  );

  const buildExeCmd = vscode.commands.registerCommand('malgorath.buildExe', () =>
    runAction('Malgorath: Сборка EXE', ['--emit=exe'])
  );

  const buildBytecodeCmd = vscode.commands.registerCommand('malgorath.buildBytecode', () =>
    runAction('Malgorath: Сборка байткода', ['--emit=bytecode'])
  );

  const decompileCmd = vscode.commands.registerCommand('malgorath.decompile', () =>
    runAction('Malgorath: Декомпиляция', ['--decompile'])
  );

  const createLaunchCmd = vscode.commands.registerCommand('malgorath.createLaunchJson', async () => {
    const folders = vscode.workspace.workspaceFolders;
    if (!folders || folders.length === 0) {
      vscode.window.showWarningMessage('Откройте папку проекта для создания .vscode/launch.json.');
      return;
    }
    const vscodeDir = path.join(folders[0].uri.fsPath, '.vscode');
    const launchFile = path.join(vscodeDir, 'launch.json');
    if (!fs.existsSync(vscodeDir)) {
      fs.mkdirSync(vscodeDir, { recursive: true });
    }
    const content = {
      version: '0.2.0',
      configurations: [
        {
          type: 'malgorath',
          request: 'launch',
          name: 'Malgorath: Отладка текущего файла',
          program: '${file}',
          cwd: '${fileDirname}',
          stopOnEntry: false,
          args: []
        }
      ]
    };
    fs.writeFileSync(launchFile, JSON.stringify(content, null, 2), 'utf8');
    const doc = await vscode.workspace.openTextDocument(vscode.Uri.file(launchFile));
    await vscode.window.showTextDocument(doc);
  });

  const openGuideCmd = vscode.commands.registerCommand('malgorath.openInstallGuide', () =>
    openInstallGuide(context)
  );

  const taskProvider = vscode.tasks.registerTaskProvider('malgorath', new MalgorathTaskProvider());
  const debugCfgProvider = vscode.debug.registerDebugConfigurationProvider(
    'malgorath',
    new MalgorathDebugConfigurationProvider()
  );
  const dapFactory = vscode.debug.registerDebugAdapterDescriptorFactory(
    'malgorath',
    new MalgorathDebugAdapterFactory()
  );
  const dapTracker = vscode.debug.registerDebugAdapterTrackerFactory(
    'malgorath',
    new MalgorathDebugTrackerFactory()
  );

  context.subscriptions.push(
    outputChannel,
    statusLangItem,
    statusRunItem,
    statusLspItem,
    completionProvider,
    runCmd,
    debugCmd,
    checkCmd,
    costCmd,
    buildExeCmd,
    buildBytecodeCmd,
    decompileCmd,
    createLaunchCmd,
    openGuideCmd,
    taskProvider,
    debugCfgProvider,
    dapFactory,
    dapTracker
  );
}

export function deactivate(): Thenable<void> | undefined {
  if (!client) {
    return undefined;
  }
  return client.stop();
}
