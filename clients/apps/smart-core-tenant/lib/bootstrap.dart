import 'package:dependencies_module/dependencies_module.dart';
import 'package:flutter/foundation.dart' show kIsWeb, visibleForTesting;
import 'package:initial_loading_module/initial_loading_module.dart';
import 'package:login_module/login_module.dart';
import 'package:onboarding_module/onboarding_module.dart';
import 'package:operacional_module/operacional_module.dart';
import 'package:tenant_module/tenant_module.dart';
import 'package:treinamento_module/treinamento_module.dart';

import 'app.dart';
import 'platform/auto_update.dart';
import 'platform/migracao_de_sessao.dart';
import 'platform/splash_atualizacao.dart';
import 'platform/url_strategy.dart';

/// Compõe os módulos, registra os serviços globais e sobe o app.
///
/// Chamado pelos entrypoints flavor-específicos (main_dev / main_prod).
/// O boot assíncrono (runBootTasks) roda DENTRO da rota '/', não aqui.
///
/// [updateFeedUrl] é a base do feed do Velopack do canal do build
/// (`…/feed/beta` no DEV, `…/feed/stable` no PROD). Só o desktop Windows
/// instalado pelo Setup usa; na Web e fora da instalação é ignorado.
///
/// Este app é exclusivo de sessões de TENANT (donos/funcionários) — o painel
/// do superusuário da plataforma é o `smart-core-admin`, que não hospeda mais
/// o `OperacionalModule` (movido para cá, já que o workspace é dos
/// funcionários do tenant, não do superusuário).
///
/// [atualizador] troca o Velopack de verdade pelo do teste de integração, que
/// roda fora da instalação do Setup.
Future<void> bootstrap(
  AppConfig config, {
  String updateFeedUrl = '',
  @visibleForTesting UpdateChecker? atualizador,
}) async {
  WidgetsFlutterBinding.ensureInitialized();

  // D6 — auto-update. O Velopack carrega ANTES de tudo: quando o Setup chama
  // o app com `--veloapp-install`/`--veloapp-uninstall`, o processo precisa
  // encerrar já, sem subir UI.
  final updateChecker = atualizador ?? criarUpdateChecker(updateFeedUrl);
  final semAutoUpdate = await updateChecker.preparar();

  // Com o app aberto, a versão nova chega pelo vigia (pergunta ao servidor a
  // cada 5 min, baixa em segundo plano e avisa; quem decide a hora de
  // reiniciar é a pessoa). Só existe na instalação do Velopack:
  // na Web e no `flutter run` não há o que atualizar.
  //
  // A versão local vem do Velopack (a que está de fato instalada); o número
  // gravado no build é a reserva. Sem sessão, nem pergunta: o RPC exige login
  // e a resposta seria só um erro no log do servidor.
  VigiaDeVersao? vigia;
  if (semAutoUpdate == null) {
    final canal = canalDoFeed(updateFeedUrl);
    vigia = VigiaDeVersao(
      checker: updateChecker,
      consultarVersao: () async =>
          usuarioDaSessao() == null ? null : consultarVersaoPublicada(canal),
      versaoLocal:
          await updateChecker.versaoInstalada() ??
          const String.fromEnvironment('SMARTCORE_APP_VERSAO'),
      ajustes: lerAjustesDoVigia(),
    );
  }

  Future<Widget> montarApp() async {
    // Path URL strategy: URLs limpas sob /v2/tenant/ (sem '#'); combina com
    // --base-href /v2/tenant/ e o SPA fallback (try_files) do Caddy. Sem isso,
    // refresh/deep-link em /v2/tenant/login retornaria 404. Só faz sentido na
    // Web — no desktop (Windows) é no-op (import condicional).
    usePlatformUrlStrategy();

    // A sessão da versão anterior precisa estar na pasta nova antes de o
    // LoginModule ler o cofre (BootStage.infra).
    await migrarSessaoDaVersaoAntiga();

    // Ordem importa: InfraModule primeiro (registra SessionService/ApiClient);
    // LoginModule depois (registra AuthService/LocalStorageService reais).
    final modules = <AppModule>[
      InfraModule(config),
      // `rotaDeCadastro`: este app é instalado no computador do tenant, e quem
      // acabou de instalá-lo não tem conta. Sem um caminho visível na tela de
      // login, o cadastro seria inalcançável — num app de desktop não há URL
      // para digitar.
      //
      // `rotaDeConvite`: a web do tenant está fechada e o app não abre links;
      // o convidado chega ao aceite por "Tenho um convite" e cola o código.
      //
      // `prefixoDeArmazenamento`: o painel do superusuário mora na mesma origem
      // na Web; com o mesmo prefixo, um app derrubava a sessão do outro.
      LoginModule(
        rotaDeCadastro: '/cadastro',
        rotaDeConvite: '/aceitar-convite',
        prefixoDeArmazenamento: 'smartcore_tenant_auth',
      ),
      // Depois do LoginModule: o passo final do wizard entra na conta pelo
      // `AuthService` que aquele módulo registra.
      OnboardingModule(),
      // O menu do tenant vai junto: o quadro é a primeira tela depois do login,
      // e sem ele não havia caminho para nenhuma configuração.
      OperacionalModule(
        drawerBuilder: TenantDrawer.new,
        // Assinatura pendente e WhatsApp fora do ar aparecem na primeira tela:
        // sem isso, a fila só para de encher e ninguém entende por quê.
        avisoBuilder: AvisosDoQuadro.new,
        // C3: sem isto o quadro não oferece "iniciar atendimento" — um app que
        // não sabe listar clientes não deve abrir esse caminho.
        buscarContatos: buscarContatosDoTenant,
        // B5: para o quadro reconhecer a conversa que o rodízio atribuiu a quem
        // está logado e avisar só essa pessoa.
        usuarioAtual: usuarioDaSessao,
        // P16: quem só lê não vê enviar, mover nem atribuir.
        podeEscrever: sessaoPodeAtender,
        // C4: a ficha completa o cliente com o formulário da tela Clientes.
        completarPeloCnpj: completarClientePeloCnpj,
        // F1 (plano 47): a ficha abre o cadastro completo do contato.
        cadastroDoContato: const CadastroDoContato(
          abrir: abrirCadastroDoContatoPorId,
          podeAlterar: podeAlterarContatos,
          vincular: vincularContatoACliente,
          tornarPrincipal: tornarEmpresaPrincipal,
        ),
      ),
      TenantModule(),
      TreinamentoModule(
        drawerBuilder: TenantDrawer.new,
        // B2: o módulo não conhece a sessão; a pergunta vem pronta daqui.
        podeAlterar: () => sessaoPodeAlterar('/tenant/treinamento'),
      ),
      InitialLoadingModule(),
    ];

    // Registro síncrono dos serviços globais no escopo-base.
    installModules(modules);
    // Disponibiliza a lista de módulos ao splash (InitialLoadingRoute).
    GetIt.instance.registerSingleton<List<AppModule>>(modules);
    // Volta da suspensão do Windows: o quadro e a conversa reabrem o stream (e
    // o token é renovado na abertura) sem esperar o vigia de silêncio nem um
    // clique. O timer só roda enquanto há stream aberto.
    //
    // Fora da Web: o navegador segura os timers de aba em segundo plano (um
    // disparo por minuto), e cada atraso desses pareceria uma retomada,
    // reabrindo o stream à toa.
    if (!kIsWeb) {
      GetIt.instance.registerLazySingleton<VigiaDeRetomada>(
        VigiaDeRetomada.new,
      );
    }

    return SmartCoreTenantApp(modules: modules, vigia: vigia);
  }

  if (!updateChecker.suportado) {
    runApp(await montarApp());
    return;
  }

  // Antes da primeira tela: havendo versão nova, o Velopack baixa, aplica e
  // reinicia o processo dentro da checagem. Sem rede, a consulta tem prazo e
  // o app abre na versão atual.
  runApp(
    SplashAtualizacao(
      verificacao: () async {
        await updateChecker.verificar();
      },
      depois: montarApp,
    ),
  );

  // O app vive na bandeja (runner Windows) e pode ficar aberto por dias: sem
  // isto, a versão nova só chegaria depois de um "Sair" ou de reiniciar o
  // computador.
  vigia?.iniciar();
}
