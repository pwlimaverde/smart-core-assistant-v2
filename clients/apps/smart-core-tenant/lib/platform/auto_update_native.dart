import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'package:velopack_flutter/velopack_flutter.dart' as velopack;

import 'update_checker.dart';
import 'vigia_de_versao.dart';

/// Variável de ambiente que troca o feed em tempo de execução. Existe para o
/// teste ponta a ponta do CI (feed local com uma versão "falsa" mais nova);
/// quem consegue definir variáveis no processo do usuário já executa código
/// como ele, então não abre porta nova.
const kFeedUrlEnv = 'SMARTCORE_UPDATE_FEED_URL';

/// Intervalo do `VigiaDeVersao` em segundos. Existe para o ensaio ponta a
/// ponta do CI (o padrão de 5 min deixaria o job esperando demais); mesma
/// justificativa de [kFeedUrlEnv].
const kIntervaloEnv = 'SMARTCORE_UPDATE_INTERVALO_S';

/// `imediato` aplica a versão nova assim que o download termina, sem a faixa
/// "Reiniciar agora / Depois". Usado pelo ensaio do CI, que não tem quem
/// clique; mesma justificativa de [kFeedUrlEnv].
const kPoliticaEnv = 'SMARTCORE_UPDATE_POLITICA';

/// Ajustes do vigia lidos do ambiente do processo.
AjustesDoVigia lerAjustesDoVigia() {
  final ambiente = Platform.environment;
  final segundos = int.tryParse(ambiente[kIntervaloEnv]?.trim() ?? '');
  return AjustesDoVigia(
    intervalo: segundos != null && segundos > 0
        ? Duration(seconds: segundos)
        : kIntervaloDoVigia,
    aplicarSemPerguntar:
        ambiente[kPoliticaEnv]?.trim().toLowerCase() == 'imediato',
  );
}

/// Monta o [UpdateChecker] do desktop. [feedUrlPadrao] vem do
/// `--dart-define=SMARTCORE_UPDATE_FEED_URL` do build.
UpdateChecker criarUpdateChecker(String feedUrlPadrao) {
  final override = Platform.environment[kFeedUrlEnv]?.trim() ?? '';
  return UpdateChecker(
    gateway: _VelopackFlutterGateway(),
    feedUrl: override.isNotEmpty ? override : feedUrlPadrao,
    suportado: Platform.isWindows,
  );
}

class _VelopackFlutterGateway implements VelopackGateway {
  /// Layout do Velopack: `<raiz>\Update.exe`, `<raiz>\packages\` e
  /// `<raiz>\current\<app>.exe`.
  Directory get _raiz => File(Platform.resolvedExecutable).parent.parent;

  @override
  bool get instalado =>
      File('${_raiz.path}${Platform.pathSeparator}Update.exe').existsSync();

  @override
  Future<void> inicializar(String feedUrl) =>
      velopack.initializeVelopack(url: feedUrl);

  @override
  Future<bool> haAtualizacao() => velopack.isUpdateAvailable();

  @override
  Future<String?> baixarAtualizacao() async {
    final info = await velopack.getLatestUpdateInfo();
    if (info == null) return null;
    // O plugin só baixa sem aplicar por esta função: o progresso vem pelo
    // stream (ignorado aqui) e o stream fecha quando o download termina. Uma
    // falha no Rust não chega como erro do stream, então a prova é o pacote
    // na pasta `packages` (o Velopack só o renomeia para o nome final depois
    // de conferir o SHA-256).
    await velopack.checkAndDownloadUpdatesWithProgress().drain<void>();
    final alvo = info.targetFullRelease;
    final sep = Platform.pathSeparator;
    final pacote = File('${_raiz.path}${sep}packages$sep${alvo.fileName}');
    if (!pacote.existsSync()) {
      throw StateError('o download de ${alvo.version} não deixou o pacote');
    }
    return alvo.version;
  }

  @override
  Future<String> versaoInstalada() => velopack.currentVersion();

  @override
  Future<void> atualizarEReiniciar() async {
    // O Velopack sai por ExitProcess, sem o runner tirar o ícone da bandeja:
    // sobraria um ícone fantasma até alguém passar o mouse.
    await _janela('removerIcone');
    try {
      await velopack.updateAndRestart();
    } finally {
      // Chegar aqui é sinal de que o processo não saiu: o feed não tinha mais
      // a versão (o plugin volta sem erro) ou a atualização falhou. O app
      // segue aberto e o ícone volta.
      await _janela('adicionarIcone');
    }
  }
}

/// Canal do runner Windows (`windows/runner/flutter_window.cpp`). Sem ele
/// (testes, `flutter run` de outro runner), não faz nada.
const _canalDaJanela = MethodChannel('smartcore/janela');

Future<void> _janela(String metodo) async {
  try {
    await _canalDaJanela.invokeMethod<void>(metodo);
  } on MissingPluginException {
    // Runner sem o canal.
  } on PlatformException {
    // Falha do runner: não impede a atualização.
  }
}

/// `true` só com a janela oculta na bandeja, não minimizada: o Flutter diz
/// `hidden` para as duas, e só a primeira pode reiniciar sem aviso (com a
/// janela minimizada, alguém pode estar no meio de um atendimento). Sem o
/// runner (testes, outro embedder), vale o estado do Flutter.
Future<bool> janelaNaBandeja() async {
  if (WidgetsBinding.instance.lifecycleState != AppLifecycleState.hidden) {
    return false;
  }
  try {
    return await _canalDaJanela.invokeMethod<bool>('naBandeja') ?? true;
  } on MissingPluginException {
    return true;
  } on PlatformException {
    return true;
  }
}
