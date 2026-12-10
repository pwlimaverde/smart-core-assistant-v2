import 'dart:async';
import 'dart:developer' as developer;
import 'dart:math';

import 'package:flutter/widgets.dart';

import 'update_checker.dart';

/// De quanto em quanto tempo o app aberto pergunta ao servidor qual é a última
/// versão publicada. A resposta é um texto curto, com cache de 60 s no
/// `control_plane`: mil apps abertos custam mil leituras de memória a cada
/// 5 min, e o `releases_server` recebe uma por minuto.
const kIntervaloDoVigia = Duration(minutes: 5);

/// Sem resposta do servidor (sem sessão, servidor velho, rede), a cada quantos
/// tiques o vigia pergunta direto ao feed do Velopack. 6 × 5 min = 30 min.
const kTiquesAteConsultarOFeed = 6;

/// Depois de uma falha, o vigia espera 1, 2, 4… tiques antes de tentar de
/// novo, até este teto (12 × 5 min = 1 h). Um download que falha não pode
/// virar 45 MB a cada 5 min.
const kTetoDaEspera = 12;

/// Prazo da pergunta ao servidor: um RPC pendurado não pode segurar o vigia.
const _prazoDaConsulta = Duration(seconds: 10);

/// Ajustes que vêm do ambiente (só o ensaio do CI muda os padrões).
@immutable
class AjustesDoVigia {
  const AjustesDoVigia({
    this.intervalo = kIntervaloDoVigia,
    this.aplicarSemPerguntar = false,
  });

  final Duration intervalo;

  /// `true` aplica assim que baixa, sem a faixa. Ver `kPoliticaEnv`.
  final bool aplicarSemPerguntar;
}

/// Onde está a atualização que o vigia encontrou.
enum EstadoDaAtualizacao {
  /// Nada a fazer (ou nada encontrado ainda).
  ocioso,

  /// Versão nova encontrada; o pacote está descendo em segundo plano.
  baixando,

  /// Pacote baixado. Com a janela à vista, a faixa pergunta; oculta na
  /// bandeja, aplica no próximo tique.
  pronta,

  /// Aplicando e reiniciando. Se der certo, o processo sai durante este
  /// estado.
  aplicando,
}

/// Pergunta ao servidor a última versão publicada no canal do app.
/// `null` = não deu para saber (ver `consultarVersaoPublicada`).
typedef ConsultaDeVersao = Future<String?> Function();

/// Faz o app aberto saber que há versão nova, sem precisar ser reaberto.
///
/// A cada [AjustesDoVigia.intervalo] (com um sorteio de ±10% para mil apps
/// abertos não perguntarem no mesmo segundo):
/// 1. pergunta ao servidor a última versão publicada (RPC leve, com cache);
/// 2. se ela difere da versão deste binário e ainda não foi tratada, pede ao
///    Velopack para conferir o feed e baixar em segundo plano — quem decide se
///    é mesmo mais nova é o Velopack, então uma versão velha no servidor nunca
///    vira downgrade;
/// 3. sem resposta do servidor, a cada [kTiquesAteConsultarOFeed] tiques
///    pergunta direto ao feed (reserva para sem sessão ou servidor sem o
///    campo).
///
/// Baixou: com a janela oculta na bandeja, aplica e reinicia (ninguém está
/// olhando); com a janela à vista, a faixa global pergunta "Reiniciar agora /
/// Depois" — reiniciar no meio de uma conversa perderia o que estava sendo
/// digitado. "Depois" esconde a faixa; a versão entra quando a janela for para
/// a bandeja ou, se o app for fechado pelo "Sair", na próxima abertura (o
/// Velopack aplica o pacote pendente ao abrir).
///
/// O timer é reagendado a cada tique, então a suspensão do Windows não
/// acumula disparos: na retomada vem um tique só.
class VigiaDeVersao extends ChangeNotifier {
  VigiaDeVersao({
    required this._checker,
    required this._consultarVersao,
    required String versaoLocal,
    this._ajustes = const AjustesDoVigia(),
    this._tiquesAteConsultarOFeed = kTiquesAteConsultarOFeed,
    Future<bool> Function()? naBandeja,
    Random? sorteio,
  }) : _versaoLocal = versaoLocal.trim(),
       _naBandeja = naBandeja ?? _ocultaPeloFlutter,
       _sorteio = sorteio ?? Random();

  final UpdateChecker _checker;
  final ConsultaDeVersao _consultarVersao;
  final String _versaoLocal;
  final AjustesDoVigia _ajustes;
  final int _tiquesAteConsultarOFeed;

  /// `true` só com a janela oculta na bandeja. O padrão lê o Flutter, que não
  /// distingue bandeja de minimizada; o app passa `janelaNaBandeja`, que
  /// pergunta ao runner.
  final Future<bool> Function() _naBandeja;
  final Random _sorteio;

  static Future<bool> _ocultaPeloFlutter() async =>
      WidgetsBinding.instance.lifecycleState == AppLifecycleState.hidden;

  EstadoDaAtualizacao _estado = EstadoDaAtualizacao.ocioso;
  String? _versaoPronta;
  bool _adiada = false;
  bool _rodando = false;
  bool _parado = false;
  Timer? _timer;

  /// Última versão anunciada pelo servidor que já passou pelo Velopack: não
  /// pergunta de novo ao feed pela mesma versão.
  String? _ultimaTratada;
  int _tiquesSemServidor = 0;
  int _falhasSeguidas = 0;
  int _tiquesDeEspera = 0;

  EstadoDaAtualizacao get estado => _estado;

  /// A versão que está pronta (a anunciada pelo servidor ou, pela consulta
  /// direta ao feed, a que o Velopack baixou).
  String? get versaoPronta => _versaoPronta;

  /// A faixa aparece com o pacote pronto (salvo "Depois") e enquanto aplica.
  bool get faixaVisivel =>
      (_estado == EstadoDaAtualizacao.pronta && !_adiada) ||
      _estado == EstadoDaAtualizacao.aplicando;

  /// Começa a vigiar. O primeiro tique vem depois de um intervalo: a checagem
  /// da abertura acabou de rodar.
  void iniciar() {
    if (_parado || _timer != null) return;
    _agendar();
  }

  void _agendar() {
    if (_parado) return;
    final base = _ajustes.intervalo.inMilliseconds;
    final variacao = (base * 0.1 * (_sorteio.nextDouble() * 2 - 1)).round();
    _timer = Timer(Duration(milliseconds: base + variacao), () async {
      await tique();
      _agendar();
    });
  }

  /// Uma rodada do vigia. Pública para os testes; o timer chama sozinho.
  @visibleForTesting
  Future<void> tique() async {
    if (_rodando || _parado) return;
    _rodando = true;
    try {
      await _rodada();
    } catch (e) {
      // Nada aqui pode derrubar o app: o próximo tique tenta de novo.
      _log('rodada do vigia falhou: $e');
    } finally {
      _rodando = false;
    }
  }

  Future<void> _rodada() async {
    switch (_estado) {
      case EstadoDaAtualizacao.baixando:
      case EstadoDaAtualizacao.aplicando:
        return;
      case EstadoDaAtualizacao.pronta:
        if (_ajustes.aplicarSemPerguntar || await _naBandeja()) {
          await _aplicar();
        }
        return;
      case EstadoDaAtualizacao.ocioso:
        break;
    }

    if (_tiquesDeEspera > 0) {
      _tiquesDeEspera--;
      return;
    }

    String? publicada;
    try {
      publicada = await _consultarVersao().timeout(_prazoDaConsulta);
    } catch (_) {
      publicada = null;
    }
    publicada = publicada?.trim();
    if (publicada != null && publicada.isEmpty) publicada = null;

    if (publicada != null) {
      _tiquesSemServidor = 0;
      if (publicada == _versaoLocal || publicada == _ultimaTratada) return;
      _log('servidor anuncia a versão $publicada (esta é $_versaoLocal)');
    } else {
      _tiquesSemServidor++;
      if (_tiquesSemServidor < _tiquesAteConsultarOFeed) return;
      _tiquesSemServidor = 0;
      _log('servidor sem resposta de versão; consultando o feed direto');
    }

    _mudar(EstadoDaAtualizacao.baixando);
    final resultado = await _checker.baixarSeHouver();
    switch (resultado) {
      case ResultadoAtualizacao.baixada:
        _falhasSeguidas = 0;
        _ultimaTratada = publicada;
        _versaoPronta = publicada ?? _checker.versaoBaixada;
        _adiada = false;
        _mudar(EstadoDaAtualizacao.pronta);
        if (_ajustes.aplicarSemPerguntar || await _naBandeja()) {
          await _aplicar();
        }
      case ResultadoAtualizacao.emDia:
        // O servidor anunciou algo que o Velopack não considera mais novo
        // (republicação, versão igual com outro nome): não insiste nela.
        _falhasSeguidas = 0;
        _ultimaTratada = publicada;
        _mudar(EstadoDaAtualizacao.ocioso);
      case ResultadoAtualizacao.falhou:
        _esperarDepoisDeFalha();
        _mudar(EstadoDaAtualizacao.ocioso);
      case ResultadoAtualizacao.ignorado:
      case ResultadoAtualizacao.naoInstalado:
      case ResultadoAtualizacao.atualizando:
      case ResultadoAtualizacao.emAndamento:
        _mudar(EstadoDaAtualizacao.ocioso);
    }
  }

  /// "Reiniciar agora" da faixa.
  Future<void> reiniciarAgora() async {
    if (_estado != EstadoDaAtualizacao.pronta) return;
    await _aplicar();
  }

  /// "Depois" da faixa: some, e a versão entra quando a janela for para a
  /// bandeja ou na próxima abertura.
  void depois() {
    if (_estado != EstadoDaAtualizacao.pronta || _adiada) return;
    _adiada = true;
    notifyListeners();
  }

  Future<void> _aplicar() async {
    _mudar(EstadoDaAtualizacao.aplicando);
    final resultado = await _checker.aplicar();
    // Voltar daqui é sinal de que o processo não saiu.
    if (resultado == ResultadoAtualizacao.emAndamento) {
      // A checagem de outra origem está com a trava: tenta no próximo tique.
      _mudar(EstadoDaAtualizacao.pronta);
      return;
    }
    _log('a versão nova não foi aplicada ($resultado); o app segue aberto');
    _versaoPronta = null;
    _ultimaTratada = null;
    _esperarDepoisDeFalha();
    _mudar(EstadoDaAtualizacao.ocioso);
  }

  void _esperarDepoisDeFalha() {
    _falhasSeguidas++;
    _tiquesDeEspera = min(1 << min(_falhasSeguidas - 1, 4), kTetoDaEspera);
  }

  void _mudar(EstadoDaAtualizacao novo) {
    if (_estado == novo) return;
    _estado = novo;
    if (!_parado) notifyListeners();
  }

  @override
  void dispose() {
    _parado = true;
    _timer?.cancel();
    super.dispose();
  }

  static void _log(String msg) =>
      developer.log(msg, name: 'smart_core_tenant.update');
}

/// O canal do feed do Velopack (`…/feed/beta` → `beta`). Vazio quando a URL
/// não termina num canal conhecido.
String canalDoFeed(String feedUrl) {
  final segmentos = Uri.tryParse(
    feedUrl.trim(),
  )?.pathSegments.where((s) => s.isNotEmpty).toList();
  final ultimo = (segmentos == null || segmentos.isEmpty) ? '' : segmentos.last;
  return (ultimo == 'beta' || ultimo == 'stable') ? ultimo : '';
}
